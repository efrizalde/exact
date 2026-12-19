#![cfg(target_os = "macos")]

//! Automated iOS Simulator + W1 verification for LLP 1245.000 Slice S2 (Multiline `textarea`):
//! compiles the real production `apple/swift/Field.swift` + `apple/swift/TextArea.swift`
//! for `iphonesimulator` and executes them on a real iOS Simulator via `xcrun simctl spawn`,
//! each paired with W1 negative controls:
//! 1. Shared `TextInputView` protocol conformance across `UITextField` and `SceneTextArea` (`UITextView`).
//! 2. Controlled value sync, newline preservation, placeholder visibility & tint colour, font/ink/alignment/direction styling.
//! 3. IME composition guard (`markedTextRange != nil`): engine value assignment during active composition
//!    postpones overwriting live marked text until composition ends, then settles cleanly.
//! 4. Readonly (`SceneFlag.fieldReadonly`) and disabled (`SceneFlag.disabled`) gating via `textView(_:shouldChangeTextIn:replacementText:)`
//!    and `textInputApplyEnabled`.
//! 5. Input, change-only (draft flushed on blur), and focus/blur native event posting + `resetRecycledInput` cleanup.
//! 6. Paired W1 negative controls:
//!    - Bypassing the `markedTextRange != nil` IME composition guard in `Field.swift` MUST fail the IME test.
//!    - Bypassing `isEditable` readonly gating in `TextArea.swift` MUST fail the readonly gate test.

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

struct SimulatorLease {
    udid: String,
    booted_by_us: bool,
    _guard: std::sync::MutexGuard<'static, ()>,
}

static SIM_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl Drop for SimulatorLease {
    fn drop(&mut self) {
        if self.booted_by_us {
            let _ = Command::new("xcrun")
                .args(["simctl", "shutdown", &self.udid])
                .output();
        }
    }
}

fn acquire_simulator() -> Option<SimulatorLease> {
    let guard = SIM_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let out = Command::new("xcrun")
        .args(["simctl", "list", "devices", "available", "-j"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let devices = json.get("devices")?.as_object()?;
    let mut runtimes: Vec<(&String, &serde_json::Value)> = devices
        .iter()
        .filter(|(rt, _)| rt.contains("iOS"))
        .collect();
    runtimes.sort_by(|a, b| b.0.cmp(a.0));
    let mut fallback_iphone: Option<String> = None;
    for (_, list) in runtimes {
        let Some(arr) = list.as_array() else {
            continue;
        };
        for dev in arr {
            if !dev
                .get("isAvailable")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            let Some(udid) = dev.get("udid").and_then(|v| v.as_str()) else {
                continue;
            };
            let state = dev.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let name = dev.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if state == "Booted" {
                return Some(SimulatorLease {
                    udid: udid.to_owned(),
                    booted_by_us: false,
                    _guard: guard,
                });
            }
            if fallback_iphone.is_none() && name.contains("iPhone") {
                fallback_iphone = Some(udid.to_owned());
            }
        }
    }
    let udid = fallback_iphone?;
    let boot = Command::new("xcrun")
        .args(["simctl", "boot", &udid])
        .output()
        .ok()?;
    if !boot.status.success()
        && !String::from_utf8_lossy(&boot.stderr)
            .contains("Unable to boot device in current state: Booted")
    {
        return None;
    }
    let ready = Command::new("xcrun")
        .args(["simctl", "bootstatus", &udid, "-b"])
        .output()
        .ok()?;
    if !ready.status.success() {
        let _ = Command::new("xcrun")
            .args(["simctl", "shutdown", &udid])
            .output();
        return None;
    }
    Some(SimulatorLease {
        udid,
        booted_by_us: true,
        _guard: guard,
    })
}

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

fn run_on_sim(sim: &SimulatorLease, bin: &Path) -> std::process::Output {
    Command::new("xcrun")
        .args(["simctl", "spawn", &sim.udid, bin.to_str().unwrap()])
        .output()
        .expect("simctl spawn")
}

fn compile_swift(files: &[&Path], defines: &[&str], out_bin: &Path) {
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

const TEXTAREA_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

enum SceneTable: UInt32 { case fieldhints = 1, textcolour = 2, fieldinsets = 3 }
enum SceneNativeEvent: UInt32 { case focus = 4, blur = 5 }
enum SceneFlag {
  static let pressable: UInt32 = 1 << 0
  static let editable: UInt32 = 1 << 1
  static let focusable: UInt32 = 1 << 2
  static let scrolls: UInt32 = 1 << 3
  static let disabled: UInt32 = 1 << 4
  static let fieldPolicy: UInt32 = 1 << 5
  static let fieldLiteral: UInt32 = 1 << 6
  static let fieldComputed: UInt32 = 1 << 7
  static let fieldEditable: UInt32 = 1 << 8
  static let fieldReadonly: UInt32 = 1 << 9
  static let fieldInput: UInt32 = 1 << 10
  static let fieldChange: UInt32 = 1 << 11
  static let fieldFocus: UInt32 = 1 << 12
  static let fieldBlur: UInt32 = 1 << 13
  static let fieldKey: UInt32 = 1 << 14
  static let nativeHover: UInt32 = 1 << 15
  static let fieldSubmit: UInt32 = 1 << 16
  static let authoredInert: UInt32 = 1 << 17
  static let layoutRtl: UInt32 = 1 << 18
  static let fieldMultiline: UInt32 = 1 << 19
}
struct ExactSceneHeader { var revision: UInt64 = 1; var generation: UInt32 = 1 }
struct ExactSceneTarget { var revision: UInt64; var node: UInt32; var generation: UInt32 }
struct ExactSceneNode { var node: UInt32; var generation: UInt32; var flags: UInt32 }
struct ExactSceneTextColour { var light: UInt32; var dark: UInt32 }
struct ExactSceneFieldInsets { let top, right, bottom, left: Float }
// The Rust bridge has a separate UTF-16 wire test. This double makes the
// delegate boundary observable without linking an engine into the probe.
func exact_mac_markdown(
  _: UnsafePointer<CChar>, _: Int, _ start: UInt32, _ end: UInt32, _ command: String, _: String
) -> UnsafeMutablePointer<CChar>? {
  if start == 4, end == 6, command == "newline" {
    return strdup("{\"selection\":[3,3],\"replacements\":[[2,8,\"\\n\"]]}")
  }
  if start == 7, end == 7, command == "paragraph" {
    return strdup("{\"selection\":[9,9],\"replacements\":[[7,7,\"\\n\\n\"]]}")
  }
  guard start == 3, end == 7, command == "selection" else { return nil }
  return strdup("{\"formats\":\"bold\",\"unavailable\":\"code\"}")
}
func exact_mac_markdown_free(_ result: UnsafeMutablePointer<CChar>) { free(result) }

struct ExactSceneFieldHints {
  var content_sizing: UInt32 = 0
  var capitalization: UInt32 = 1
  var keyboard: UInt32 = 0
  var returnkey: UInt32 = 0
  var content: UInt32 = 0
  var correction_off: UInt32 = 0
  var spelling_off: UInt32 = 0
  var secure: UInt32 = 0
  var coloured: UInt32 = 0
  var light: UInt32 = 0
  var dark: UInt32 = 0
  var markdown: UInt32 = 0
}
final class ShownAuthority {
  let raw = OpaquePointer(bitPattern: 0x100)!
}
struct ShownTarget {
  var target: ExactSceneTarget
  let authority = ShownAuthority()
}
struct NativeTarget {
  let target: ExactSceneTarget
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

var g_posted_texts: [(ExactSceneTarget, String)] = []
var g_posted_focus: [(UInt32, SceneNativeEvent)] = []

func postFieldText(
  _ session: UnsafeMutableRawPointer, _ target: UnsafePointer<ExactSceneTarget>,
  _ identity: OpaquePointer, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
  _ capture: FieldCapture, _ queued: UnsafeMutablePointer<Bool>
) -> Bool {
  let text = bytes.map { String(decoding: UnsafeBufferPointer(start: $0, count: count), as: UTF8.self) } ?? ""
  g_posted_texts.append((target.pointee, text))
  queued.pointee = true
  return true
}

func searchFieldOwner(_ field: UITextField) -> SessionView? { nil }
final class Snapshot {
  let raw = UnsafeMutableRawPointer.allocate(byteCount: 1, alignment: 1)
  deinit { raw.deallocate() }
  var header = ExactSceneHeader()
  var nodes: [UInt32: ExactSceneNode] = [:]
  var texts: [UInt32: String] = [:]
  var fonts: [UInt32: Float] = [:]
  var colours: [UInt32: ExactSceneTextColour] = [:]
  var insets: [UInt32: ExactSceneFieldInsets] = [:]
  var hints: [UInt32: ExactSceneFieldHints] = [:]
  var placeholders: [UInt32: String] = [:]
  var inertIds = Set<UInt32>()

  func node(_ id: UInt32) -> ExactSceneNode? { nodes[id] }
  func text(_ id: UInt32) -> String { texts[id] ?? "" }
  func font(_ id: UInt32) -> Float? { fonts[id] }
  func inert(_ id: UInt32) -> Bool { inertIds.contains(id) }
  func acceptsTarget(_ id: UInt32, generation: UInt32) -> Bool { !inert(id) && node(id)?.generation == generation }
  func shown(_ target: ExactSceneTarget) -> ShownTarget? { ShownTarget(target: target) }
  func nativeTarget(_ id: UInt32) -> NativeTarget? {
    nodes[id].map { NativeTarget(target: ExactSceneTarget(revision: header.revision, node: id, generation: $0.generation)) }
  }
  func row<T>(_ id: UInt32, _ table: SceneTable) -> T? {
    switch table {
    case .fieldhints: return hints[id] as? T
    case .textcolour: return colours[id] as? T
    case .fieldinsets: return insets[id] as? T
    }
  }
}

final class TestWindow: UIWindow {
  override var isKeyWindow: Bool { true }
}

final class SessionView: UIView {
  weak var caretRequest: UIView?
  var session: UnsafeMutableRawPointer? = UnsafeMutableRawPointer.allocate(byteCount: 8, alignment: 8)
  var snapshot: Snapshot? = Snapshot()
  var views: [UInt32: UIView] = [:]
  var fieldValues: [UInt32: String] = [:]
  var dirtyFields: [UInt32: String?] = [:]
  var changeDrafts: [UInt32: FieldChangeDraft] = [:]
  var composingFields: [UInt32: FieldComposition] = [:]
  var postedRuns = 0
  var acknowledgement: CFRunLoopObserver?

  deinit { session?.deallocate() }
  func worked(_ kind: String, _ id: UInt32) {}
  func listensToFieldEdits() -> Bool { true }
  func refuse(_ msg: String) {}
  func rememberFloatingSearch(_ field: UITextField) {}
  func preserveSearchFont(_ field: UITextField, _ scene: Snapshot, _ id: UInt32) -> Bool { false }
  func sessionError() -> String { "err" }
  func runPosted(shown: Bool = false) {}
  func platformFont(_ id: UInt32) -> UIFont {
    UIFont.systemFont(ofSize: CGFloat(snapshot?.font(id) ?? 16))
  }
  func packedControlColour(_ light: UInt32, _ dark: UInt32) -> UIColor {
    UIColor(
      red: CGFloat(light >> 24 & 255) / 255,
      green: CGFloat(light >> 16 & 255) / 255,
      blue: CGFloat(light >> 8 & 255) / 255,
      alpha: CGFloat(light & 255) / 255
    )
  }
  func deliverFieldInput(
    _ session: UnsafeMutableRawPointer, _ target: ExactSceneTarget, _ delivered: String,
    _ capture: FieldCapture
  ) {
    guard let shown = snapshot?.shown(target) else { settleFields(); return }
    _ = deliverText(shown, delivered, capture: capture)
  }
  func nativeInput(_ target: NativeTarget, _ kind: SceneNativeEvent) {
    g_posted_focus.append((target.target.node, kind))
  }
  func compositionCapture(_ id: UInt32, extending capture: FieldCapture) -> FieldCapture { capture }
  func retainCompositionCapture(_ id: UInt32, _ capture: FieldCapture) {}
  func clearCompositionCapture(_ id: UInt32) {}
  func consumeQueuedFieldCapture(_ id: UInt32, _ capture: FieldCapture) {}
  func rememberFieldDelivery(_ id: UInt32, _ value: String) {}
  func settleFieldDelivery(_ id: UInt32, _ field: UITextField) {}
  func holdUnpostedFieldCapture(_ id: UInt32, _ field: UITextField, _ composition: FieldComposition) {}
  func unpostedFieldCapture(_ field: UITextField, matching value: String) -> FieldCapture? { nil }
  func clearUnpostedFieldCapture(_ field: UITextField) {}
  func applyTextInputHints(_ id: UInt32, _ input: TextInputView) -> Bool {
    guard let snapshot, let r = snapshot.hints[id] else { return false }
    let value = snapshot.placeholders[id] ?? ""
    let colour = r.coloured != 0 ? packedControlColour(r.light, r.dark) : nil
    input.textInputSetPlaceholder(value, colour: colour)
    return input.textInputApplyTraits(
      r.capitalization == 0 ? .none : .sentences,
      nil,
      r.keyboard == 5 ? .emailAddress : .default,
      r.returnkey == 1 ? .done : .default,
      nil,
      r.correction_off != 0 ? .no : .default,
      r.spelling_off != 0 ? .no : .default,
      r.secure != 0
    )
  }
  func textInputAlignmentFor(_ id: UInt32) -> NSTextAlignment? { .natural }
}

@MainActor
private func setSceneTraits<T: UIView>(_: T, _ view: UIView, _ traits: UIAccessibilityTraits) {
  view.accessibilityTraits = traits
}

typealias Receive = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void
struct ExactSceneAcknowledgement {
  let commands: [(UInt32, UInt32)]
}
func takeFieldCommands(_ owner: UnsafeMutableRawPointer, _ buffer: UnsafeMutableRawPointer, _ receive: Receive) -> UInt32 {
  receive(buffer, 60, 1)
  return 1
}
func acknowledgeFieldCommands(_ owner: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement, _ buffer: UnsafeMutableRawPointer, _ receive: Receive) -> UInt32 {
  for (kind, argument) in ack.commands { receive(buffer, kind, argument) }
  return UInt32(ack.commands.count)
}
@MainActor enum KeyboardHost {
  static func revealInsertionPoint(_ input: UIView & UITextInput, in owner: SessionView) {
    owner.caretRequest = input
  }
  static func owns(_ input: UIView, in view: SessionView) -> Bool { input.isDescendant(of: view) }
  static func firstResponder(in view: UIView) -> UIView? {
    if view.isFirstResponder { return view }
    for child in view.subviews {
      if let input = firstResponder(in: child) { return input }
    }
    return nil
  }
}

@main
@MainActor
struct TextAreaProbeMain {
  nonisolated static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  static func main() {
    let window = TestWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    window.makeKeyAndVisible()
    window.layoutIfNeeded()
    let s = host.snapshot!

    // Stand in for a trait owned by UIKit. An empty scene update must leave it in place.
    for editor in [SceneTextArea(frame: .zero), GrowingTextArea(frame: .zero)] {
      editor.accessibilityTraits = .header
      setSceneTraits(host, editor, [])
      check(editor.accessibilityTraits.contains(.header), "scene replaced native editor traits")
      editor.textInputApplyEnabled(false, editable: true, readonly: false)
      setSceneTraits(host, editor, .notEnabled)
      check(editor.accessibilityTraits.contains([.header, .notEnabled]), "disabled editor traits")
      setSceneTraits(host, editor, [])
      check(!editor.accessibilityTraits.contains(.notEnabled), "inert alone is not disabled")
      editor.textInputApplyEnabled(true, editable: true, readonly: true)
      check(!editor.accessibilityTraits.contains(.notEnabled), "readonly editor reported disabled")
      setSceneTraits(host, editor, .notEnabled)
      editor.textInputResetRecycled()
      check(editor.accessibilityTraits.contains(.header) && !editor.accessibilityTraits.contains(.notEnabled),
        "recycled editor kept scene traits")
    }

    // Native editor content must keep scrolling under a stationary material.
    let note = SceneTextArea(frame: CGRect(x: 16, y: 220, width: 300, height: 100))
    host.addSubview(note)
    note.font = .systemFont(ofSize: 17)
    note.textContainerInset = UIEdgeInsets(top: 24, left: 21, bottom: 24, right: 21)
    note.textContainer.lineFragmentPadding = 0
    note.text = String(repeating: "Line\n", count: 12)
    note.layoutIfNeeded()
    let nativeChildren = note.subviews
    let material = installMaterial(note)
    note.layoutIfNeeded()
    check(nativeChildren.allSatisfy { $0.superview === note }, "material captured editor content")
    let first = note.caretRect(for: note.beginningOfDocument)
    let start = note.convert(first, to: host)
    note.contentOffset.y = 42
    note.layoutIfNeeded()
    check(note.convert(first, to: host).minY == start.minY - 42, "the editor must scroll")
    func coversEditor() -> Bool {
      material.frame.size == note.bounds.size && material.frame.minX == note.bounds.minX
        && abs(material.frame.minY - note.bounds.minY) < 0.001
    }
    check(coversEditor(), "the material scrolled with the editor")
    note.frame.size.width = 260
    host.layoutIfNeeded()
    note.layoutIfNeeded()
    check(coversEditor(), "the material missed a resize: \(material.frame) for \(note.bounds)")
    // A rotation can move a background sideways without changing the text view's origin.
    material.frame.origin.x = note.textContainerInset.left
    note.setNeedsLayout()
    note.layoutIfNeeded()
    check(coversEditor(), "material kept the text inset after rotation")
    note.removeFromSuperview()

    // 1. Mount both UITextField (id=1) and SceneTextArea/UITextView (id=2) side by side.
    // This probe runs without UIApplication to dispatch target actions.
    final class Editor: UITextField {
      // UIKit can deliver a pending key while the host clears the selection.
      var pendingKey: String?
      override var selectedTextRange: UITextRange? {
        didSet {
          if selectedTextRange == nil { deliverKey() }
        }
      }
      func deliverKey() {
        guard let key = pendingKey else { return }
        pendingKey = nil
        insertText(key)
      }
      override func sendAction(_ action: Selector, to target: Any?, for event: UIEvent?) {
        if action == #selector(SessionView.edit(_:)), let host = target as? SessionView {
          host.edit(self)
        } else {
          super.sendAction(action, to: target, for: event)
        }
      }
    }
    let single = Editor(frame: CGRect(x: 16, y: 20, width: 300, height: 40))
    single.tag = 1
    host.views[1] = single
    host.addSubview(single)
    host.installField(single)
    s.nodes[1] = ExactSceneNode(
      node: 1, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldPolicy | SceneFlag.fieldComputed | SceneFlag.fieldInput
    )
    s.texts[1] = "Single"
    host.fieldFace(1)
    check(single.text == "Single", "UITextField initial controlled sync failed")

    let area = GrowingTextArea(frame: CGRect(x: 16, y: 80, width: 300, height: 120))
    area.tag = 2
    host.views[2] = area
    host.addSubview(area)
    host.installTextArea(area)
    s.nodes[2] = ExactSceneNode(
      node: 2, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldInput | SceneFlag.fieldFocus | SceneFlag.fieldBlur
    )
    s.fonts[2] = 18
    s.colours[2] = ExactSceneTextColour(light: 0x112233FF, dark: 0x112233FF)
    s.hints[2] = ExactSceneFieldHints(capitalization: 1, keyboard: 0, returnkey: 0, coloured: 1, light: 0x8899AAFF, dark: 0x8899AAFF)
    s.insets[2] = ExactSceneFieldInsets(top: 3, right: 7, bottom: 5, left: 19)
    s.placeholders[2] = "Write, then fold"
    s.texts[2] = ""
    host.fieldFace(2)
    area.layoutIfNeeded()
    check(area.font?.pointSize == 18, "textarea font size must sync to 18pt")

    s.hints[2]!.content_sizing = 1
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(!area.isScrollEnabled, "a fitting composer must leave scrolling to its parent")
    area.text = Array(repeating: "line", count: 14).joined(separator: "\n")
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(area.isScrollEnabled, "an overflowing composer must scroll to keep its caret visible")
    area.contentOffset.y = 24
    area.text = ""
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(!area.isScrollEnabled && area.contentOffset == .zero, "a cleared composer must return to its origin")
    s.hints[2]!.content_sizing = 0
    area.setNeedsLayout()
    area.layoutIfNeeded()
    check(area.isScrollEnabled, "a fixed textarea keeps native scrolling")

    // Placeholder is visible when text is empty, and hides once multiline text is synced.
    let placeholderLabel = area.subviews.compactMap { $0 as? UILabel }.first
    check(placeholderLabel != nil, "SceneTextArea must host placeholder UILabel")
    check(placeholderLabel?.isHidden == false, "placeholder must be visible when textarea text is empty")
    check(placeholderLabel?.text == "Write, then fold", "placeholder text mismatch")

    check(area.textContainerInset == UIEdgeInsets(top: 3, left: 19, bottom: 5, right: 7)
      && area.textContainer.lineFragmentPadding == 0, "textarea must edit inside its scene content box")
    check(placeholderLabel?.frame.origin == CGPoint(x: 19, y: 3), "placeholder must use the same content origin")
    s.insets[2] = nil
    host.fieldFace(2)
    area.layoutIfNeeded()
    check(area.textContainerInset == .zero && placeholderLabel?.frame.origin == .zero,
      "removing the scene insets must clear the editor and placeholder together")

    // 2. Controlled multiline value sync with embedded newlines hides placeholder.
    s.texts[2] = "Line 1\nLine 2"
    host.fieldFace(2)
    check(area.text == "Line 1\nLine 2", "textarea must preserve embedded newlines; got \(String(describing: area.text))")
    check(placeholderLabel?.isHidden == true, "placeholder must hide when textarea has text")

    // Focus and select through the same command drain the engine calls.
    let owner = host.session!
    func select(_ id: UInt32) {
      let ack = id == 1 ? nil : ExactSceneAcknowledgement(commands: [(60, id)])
      check(host.applyFieldCommands(owner, ack), "missing selection command")
    }
    func covers(_ editor: any TextInputView) -> Bool {
      guard editor.isFirstResponder, let range = editor.selectedTextRange else { return false }
      return editor.offset(from: editor.beginningOfDocument, to: range.start) == 0
        && editor.offset(from: range.end, to: editor.endOfDocument) == 0
    }
    select(99)
    check(!single.isFirstResponder && !area.isFirstResponder, "missing field stole focus")
    // Responder callbacks can retire a field before UIKit returns control.
    final class RetiringField: UITextField {
      override func becomeFirstResponder() -> Bool {
        guard super.becomeFirstResponder() else { return false }
        textInputHost?.views[1] = nil
        return true
      }
    }
    let retired = RetiringField(frame: single.frame)
    retired.tag = 1
    retired.text = "Old"
    host.views[1] = retired
    host.installField(retired)
    host.addSubview(retired)
    select(1)
    check(retired.isFirstResponder && host.views[1] == nil && !covers(retired),
      "selection reached a field retired during focus")
    retired.removeFromSuperview()
    host.views[1] = single
    select(1)
    check(covers(single), "selectText must focus and select the whole field")
    single.setMarkedText("ni", selectedRange: NSRange(location: 2, length: 0))
    check(single.markedTextRange != nil, "missing marked field text")
    select(1)
    select(2)
    check(single.isFirstResponder && single.markedTextRange != nil, "selection interrupted composition")
    for id: UInt32 in [1, 2] {
      let edit = ExactSceneAcknowledgement(commands: [(61, id), (64, 120), (65, 0)])
      check(!host.applyFieldCommands(owner, edit), "replacement interrupted composition")
    }
    check(single.isFirstResponder && single.markedTextRange != nil, "replacement committed marked text")
    single.unmarkText()
    s.nodes[2]!.flags |= SceneFlag.disabled
    select(2)
    check(single.isFirstResponder, "disabled field stole focus")
    s.nodes[2]!.flags &= ~SceneFlag.disabled
    area.isHidden = true
    select(2)
    check(single.isFirstResponder, "hidden field stole focus")
    area.isHidden = false
    s.inertIds.insert(2)
    select(2)
    check(single.isFirstResponder, "inert field stole focus")
    s.inertIds.remove(2)
    select(2)
    check(covers(area), "selectText must cover all lines")
    area.selectedRange = NSRange(location: 2, length: 0)
    host.applyEditorCommand(2, 2)
    check(area.selectedRange == NSRange(location: 2, length: 0), "plain focus moved the caret")
    _ = area.resignFirstResponder()
    g_posted_focus.removeAll()
    g_posted_texts.removeAll()
    single.text = "Single"
    host.settleFields()

    host.textFieldDidBeginEditing(single)
    host.textFieldDidEndEditing(single)
    check(g_posted_focus.isEmpty, "unsubscribed field must not post")
    s.nodes[1]!.flags |= SceneFlag.fieldFocus
    host.textFieldDidBeginEditing(single)
    host.textFieldDidEndEditing(single)
    check(g_posted_focus.count == 1 && g_posted_focus[0].0 == 1 && g_posted_focus[0].1 == .focus,
      "single-line field must deliver only the subscribed focus event")
    s.nodes[1]!.flags |= SceneFlag.fieldBlur
    s.inertIds.insert(1)
    host.textFieldDidBeginEditing(single)
    s.inertIds.remove(1)
    s.nodes[1]!.flags |= SceneFlag.disabled
    host.textFieldDidBeginEditing(single)
    s.nodes[1]!.flags &= ~SceneFlag.disabled
    let stale = UITextField()
    stale.tag = 1
    host.textFieldDidEndEditing(stale)
    check(g_posted_focus.count == 1, "stale, disabled and inert editors must not post")
    host.textFieldDidEndEditing(single)
    check(g_posted_focus.count == 2 && g_posted_focus.last?.1 == .blur,
      "subscribed field must deliver blur once")

    // Editing can outrun a reply. Leave a queued or newer value alone and roll back only
    // a rejected edit whose bytes are still in the editor.
    for input: TextInputView in [single, area] {
      let id = UInt32(input.tag)
      let baseline = input.textInputText
      let delivered = "e\u{301}"
      let live = "é"
      input.textInputText = delivered
      let posts = g_posted_texts.count
      if let field = input as? UITextField {
        host.edit(field)
      } else {
        host.textViewDidChange(area)
      }
      check(g_posted_texts.count == posts + 1 && g_posted_texts.last?.0.node == id
        && g_posted_texts.last?.1.utf8.elementsEqual(delivered.utf8) == true,
        "one edit must post the original bytes once for editor \(id), live \(Array(input.textInputText.utf8)), outputs \(g_posted_texts)")
      host.settleFields([id])
      check(input.textInputText.utf8.elementsEqual(delivered.utf8), "a queued edit was rolled back")
      input.textInputText = live
      host.settleFields([])
      check(input.textInputText.utf8.elementsEqual(live.utf8), "a newer spelling was overwritten")
      host.dirtyFields[id] = live
      host.settleFields([])
      check(input.textInputText == baseline, "a rejected edit survived settlement")
    }

    // 3. Focus, multiline edit input delivery, and blur events.
    host.caretRequest = nil
    host.textViewDidBeginEditing(area)
    #if SCROLL
      check(host.caretRequest === area, "focus skipped the inline editor")
      host.caretRequest = nil
      host.textViewDidChangeSelection(area)
      check(host.caretRequest === area, "selection waited for a keystroke")
    #endif
    check(g_posted_focus.count == 3 && g_posted_focus.last?.0 == 2 && g_posted_focus.last?.1 == .focus, "textarea focus event must post")
    area.text = "Line 1\nLine 2\nLine 3"
    host.textViewDidChange(area)
    check(
      g_posted_texts.last?.0.node == 2 && g_posted_texts.last?.1 == "Line 1\nLine 2\nLine 3",
      "textarea edit must post full multiline string; got \(g_posted_texts)"
    )
    host.textViewDidEndEditing(area)
    check(g_posted_focus.count == 4 && g_posted_focus.last?.0 == 2 && g_posted_focus.last?.1 == .blur, "textarea blur event must post")

    // 4. IME composition guard (`markedTextRange != nil`): engine echo/assignment during active
    //    IME composition MUST NOT overwrite the live marked text until composition finishes!
    s.texts[2] = "Line 1\nLine 2\nLine 3"
    let observer = NotificationCenter.default.addObserver(
      forName: NSTextStorage.didProcessEditingNotification, object: area.textStorage, queue: nil
    ) { _ in check(false, "echoing a multiline edit rewrote text storage") }
    host.fieldFace(2)
    NotificationCenter.default.removeObserver(observer)
    host.settleFields()
    area.becomeFirstResponder()
    area.setMarkedText("nihao", selectedRange: NSRange(location: 5, length: 0))
    check(area.markedTextRange != nil, "UITextView must have active markedTextRange for IME guard check")
    // Drain the edit turn produced by `setMarkedText` (mirrors engine answering the composition edit).
    host.settleFields()
    let markedSnapshot = area.text ?? ""
    s.texts[2] = "EngineOverwrite"
    host.fieldFace(2)
    host.settleFields()
    check(
      area.text == markedSnapshot,
      "IME markedTextRange != nil MUST block engine overwrite during composition; got \(String(describing: area.text))"
    )
    // Ending composition via unmarkText + selection change releases the postponed engine value.
    area.unmarkText()
    host.textViewDidChangeSelection(area)
    let deadline = Date().addingTimeInterval(2)
    while host.composingFields[2] != nil && Date() < deadline {
      RunLoop.main.run(mode: .default, before: deadline)
    }
    check(
      area.text == "EngineOverwrite",
      "after IME composition ends, postponed engine value must settle; got \(String(describing: area.text))"
    )

    // Drive UIKit's own edit callbacks through overflow and back. The mock
    // scene acknowledges each accepted value before the next keystroke.
    s.hints[2]!.content_sizing = 1
    area.frame.size.height = 100
    for insets: ExactSceneFieldInsets in [
      .init(top: 3, right: 7, bottom: 5, left: 19),
      .init(top: 0, right: 0, bottom: 0, left: 0),
    ] {
      s.insets[2] = insets
      s.texts[2] = "A"
      host.fieldFace(2)
      area.selectedRange = NSRange(location: 1, length: 0)
      let original = area.frame
      for lines in [2, 3, 4, 5, 6, 5, 4, 3, 2, 1] {
        let count = g_posted_texts.count
        if lines > area.text.count { area.insertText("\n") } else { area.deleteBackward() }
        let expected = "A" + String(repeating: "\n", count: lines - 1)
        check(g_posted_texts.count == count + 1 && g_posted_texts.last?.1 == expected,
          "each insert or delete must deliver the complete value once")
        s.texts[2] = expected
        host.fieldFace(2)
        host.settleFields()
        area.setNeedsLayout()
        area.layoutIfNeeded()
        check(area.selectedRange == NSRange(location: lines, length: 0),
          "acknowledging a growing edit moved the caret")
        check(area.frame == original, "the editor must leave frame ownership to layout")
        if lines == 6 { check(area.isScrollEnabled, "editing through the cap must enable scrolling") }
        if lines == 1 {
          check(!area.isScrollEnabled && area.contentOffset == .zero,
            "deleting back to one line must return scrolling to the parent")
        }
      }
    }
    s.hints[2]!.content_sizing = 0

    // 5. Readonly & disabled gating (`isEditable`, `shouldChangeTextIn`).
    s.nodes[2] = ExactSceneNode(
      node: 2, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldReadonly
    )
    area.textInputApplyEnabled(true, editable: true, readonly: true)
    check(area.isEditable == false, "readonly textarea must set UITextView.isEditable = false")
    check(
      host.textView(area, shouldChangeTextIn: NSRange(location: 0, length: 0), replacementText: "x") == false,
      "readonly textarea must refuse text changes in delegate"
    )
    area.textInputApplyEnabled(false, editable: true, readonly: false)
    check(area.isEditable == false && area.isUserInteractionEnabled == false, "disabled textarea must disable editing and interaction")

    // Only the current, writable source editor adds formatting to the system menu.
    let sourceEditor = MarkdownTextArea(frame: area.frame)
    sourceEditor.tag = 4
    host.views[4] = sourceEditor
    host.addSubview(sourceEditor)
    host.installTextArea(sourceEditor)
    s.nodes[4] = ExactSceneNode(
      node: 4, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldInput
    )
    sourceEditor.text = "🎵 note"
    let word = NSRange(location: 3, length: 4)
    sourceEditor.selectedRange = word
    let system = UIAction(title: "Copy") { _ in }
    func menu() -> UIMenu? {
      host.textView(sourceEditor, editMenuForTextIn: word, suggestedActions: [system])
    }
    check(menu() == nil, "plain textarea gained a format menu")
    s.hints[4] = ExactSceneFieldHints(markdown: 1)
    let actions = menu()?.children
    check(actions?.first?.title == "Copy", "system actions must survive")
    let formats = (actions?.last as? UIMenu)?.children.compactMap { $0 as? UIAction } ?? []
    check(formats.first { $0.title == "Bold" }?.state == .on, "active format was lost")
    check(!formats.contains { $0.title == "Inline Code" }, "unavailable command was offered")
    sourceEditor.delegate = nil
    check(menu() == nil, "detached source editor permitted a command")
    sourceEditor.delegate = host
    s.inertIds.insert(4)
    check(menu() == nil, "inert source editor permitted a command")
    s.inertIds.remove(4)
    sourceEditor.isEditable = false
    check(menu() == nil, "read-only source editor permitted a command")
    sourceEditor.isEditable = true
    check(sourceEditor.becomeFirstResponder(), "Markdown editor did not focus")
    for (mode, soft): (UInt32, Bool) in [(1, false), (2, false), (2, true), (0, false)] {
      sourceEditor.text = "🎵 note"
      sourceEditor.selectedRange = NSRange(location: 7, length: 0)
      s.hints[4] = ExactSceneFieldHints(markdown: mode)
      let before = g_posted_texts.count
      if soft {
        let shift = sourceEditor.keyCommands?.first { $0.input == "\r" && $0.modifierFlags == .shift }
        guard let action = shift?.action, shift?.wantsPriorityOverSystemBehavior == true,
          sourceEditor.target(forAction: action, withSender: shift) as? UIView === sourceEditor
        else { fatalError("Shift-Return did not reach the editor") }
        // simctl spawn runs without a UIApplication. Invoke the command UIKit chose.
        _ = sourceEditor.perform(action)
      } else {
        sourceEditor.insertText("\n")
      }
      let expected = mode == 2 && !soft ? "🎵 note\n\n" : "🎵 note\n"
      check(sourceEditor.text == expected, "the live field mode must decide Return")
      check(sourceEditor.selectedRange.location == expected.utf16.count, "lost caret after Return")
      check(g_posted_texts.count == before + 1, "Return must be one native edit")
      host.settleFields()
    }

    s.hints[4] = ExactSceneFieldHints(markdown: 1)
    sourceEditor.text = "A **🌊** B"
    sourceEditor.selectedRange = NSRange(location: 4, length: 2)
    let beforeReturn = g_posted_texts.count
    sourceEditor.insertText("\n")
    check(sourceEditor.text == "A \n B", "Return left literal delimiters")
    check(sourceEditor.selectedRange == NSRange(location: 3, length: 0), "Return lost its caret")
    check(g_posted_texts.count == beforeReturn + 1, "Return must be one native edit")
    host.settleFields()
    check(sourceEditor.resignFirstResponder(), "Markdown editor did not blur")

    // 6. Change-only textarea (id=3): edits stage draft without immediate post, then flush on blur.
    let changeArea = SceneTextArea(frame: CGRect(x: 16, y: 220, width: 300, height: 100))
    changeArea.tag = 3
    host.views[3] = changeArea
    host.addSubview(changeArea)
    host.installTextArea(changeArea)
    s.nodes[3] = ExactSceneNode(
      node: 3, generation: 1,
      flags: SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
        | SceneFlag.fieldComputed | SceneFlag.fieldChange
    )
    s.texts[3] = "Initial"
    host.fieldFace(3)
    let countBefore = g_posted_texts.count
    host.textViewDidBeginEditing(changeArea)
    changeArea.text = "Initial\nEdited"
    host.textViewDidChange(changeArea)
    check(g_posted_texts.count == countBefore, "change-only textarea must defer post until blur")
    s.header.revision += 1
    host.textViewDidEndEditing(changeArea)
    check(
      g_posted_texts.count == countBefore + 1 && g_posted_texts.last?.0.node == 3
        && g_posted_texts.last?.0.revision == s.header.revision
        && g_posted_texts.last?.1 == "Initial\nEdited",
      "change-only textarea must flush draft on blur; got \(g_posted_texts)"
    )

    for replace in [false, true] {
      host.textViewDidBeginEditing(changeArea)
      changeArea.text += "!"
      host.textViewDidChange(changeArea)
      check(host.textInputChangeDraftPending(UInt32(3)), "draft must exist before the scene changes")
      s.header.revision += 1
      if replace { s.nodes[3]?.generation += 1 } else { s.inertIds.insert(3) }
      host.textViewDidEndEditing(changeArea)
      check(g_posted_texts.count == countBefore + 1, "inert and replaced fields must drop drafts")
      s.inertIds.remove(3)
    }

    let singleID = UInt32(single.tag)
    s.hints[singleID] = ExactSceneFieldHints(capitalization: 0, returnkey: 1, correction_off: 1, secure: 1)
    _ = host.applyTextInputHints(singleID, single)
    check(single.isSecureTextEntry, "the secure hint did not reach the field")
    check(single.becomeFirstResponder(), "secure field did not focus")
    check(!host.applyTextInputHints(singleID, single) && single.isSecureTextEntry,
      "reapplying identical secure input traits must not reload the keyboard")
    check(single.autocapitalizationType == .none && single.autocorrectionType == .no
      && single.spellCheckingType == .no, "a refresh restored suggestions on a secure field")
    s.hints[singleID]!.returnkey = 0
    check(host.applyTextInputHints(singleID, single) && single.returnKeyType == .default,
      "a different Return key must refresh the secure field")
    s.hints[singleID] = ExactSceneFieldHints()
    check(host.applyTextInputHints(singleID, single) && !single.isSecureTextEntry
      && single.autocapitalizationType == .sentences, "ordinary text traits did not return")

    // UIKit must see the replacement in the live editor. Only the typed keys go to the app.
    single.text = ""
    single.frame.size.width = 80
    let beforeReply = g_posted_texts.count
    var edits = [String]()
    let observe = UIAction { _ in edits.append(single.text ?? "") }
    single.addAction(observe, for: .editingChanged)
    let typed = "abcdefghijklmnopq"
    let upper = typed.uppercased()
    single.insertText(typed)
    single.layoutIfNeeded()
    single.pendingKey = "7"
    s.texts[1] = upper
    host.fieldFace(1)
    host.settleFields()
    single.layoutIfNeeded()
    let caret = single.caretRect(for: single.endOfDocument)
    let visible = single.convert(caret, from: single.textInputView)
    check(single.bounds.intersects(visible), "uppercase reply hid the caret at \(visible)")
    single.deliverKey()
    single.removeAction(observe, for: .editingChanged)
    check(edits == [typed, upper, upper + "7"], "controlled reply reset the live editor: \(edits)")
    let posted = g_posted_texts.dropFirst(beforeReply).map { $0.1 }
    check(posted == [typed, upper + "7"], "controlled input posted \(posted)")

    // 7. Recycle each editor after an edit.
    single.isSecureTextEntry = true
    host.resetRecycledInput(1, single)
    check(single.text == "" && host.dirtyFields[1] == nil && host.fieldValues[1] == nil,
      "recycled secure field retained its text or pending input")
    single.isSecureTextEntry = false
    host.resetRecycledInput(3, changeArea)
    check(changeArea.text == "", "resetRecycledInput must clear SceneTextArea text")
    check(host.fieldValues[3] == nil && host.dirtyFields[3] == nil, "resetRecycledInput must clear session field maps")

    // Restore the editor disabled by the policy test.
    s.nodes[2]!.flags = SceneFlag.editable | SceneFlag.fieldMultiline | SceneFlag.fieldPolicy
      | SceneFlag.fieldComputed | SceneFlag.fieldInput
    area.textInputApplyEnabled(true, editable: true, readonly: false)
    for id: UInt32 in [1, 2] {
      let field = host.views[id] as! any TextInputView
      field.textInputText = "a🌊z"
      let words: [(UInt32, UInt32)] = [(61, id), (62, 1), (63, 3), (64, 120), (65, 3)]
      let before = g_posted_texts.count
      check(host.applyFieldCommands(owner, ExactSceneAcknowledgement(commands: words)),
        "replacement must reach the focused field")
      let caret = field.selectedTextRange.map { field.offset(from: field.beginningOfDocument, to: $0.end) }
      check(caret == 2 && field.textInputText == "axz", "replace a UTF-16 range and move to its end")
      check(g_posted_texts.count == before + 1 && g_posted_texts.last?.1 == "axz",
        "each replacement must publish the result once")
    }
    area.undoManager?.undo()
    check(area.text == "a🌊z", "undo the multiline replacement in one step")
    area.selectedRange = NSRange(location: 1, length: 2)
    let live: [(UInt32, UInt32)] = [(61, 2), (64, 0x1F334), (64, 97), (65, 0)]
    let beforeLive = g_posted_texts.count
    for flag in [SceneFlag.disabled, SceneFlag.fieldReadonly] {
      s.nodes[2]!.flags |= flag
      check(!host.replaceTextCommand(live[...]), "protected field accepted a replacement")
      s.nodes[2]!.flags &= ~flag
    }
    s.inertIds.insert(2)
    check(!host.replaceTextCommand(live[...]), "inert editor accepted a replacement")
    s.inertIds.remove(2)
    check(!host.replaceTextCommand(live.dropLast()), "unfinished edit took focus")
    let partial: [(UInt32, UInt32)] = [(61, 2), (62, 0), (65, 3)]
    check(!host.replaceTextCommand(partial[...]), "partial range took focus")
    var pending: TextReplacement?
    for (kind, word) in live {
      TextReplacement.consume(&pending, kind, word) { edit in
        for invalid in [NSRange(location: -1, length: 1), NSRange(location: 0, length: -1)] {
          check(edit.ranges(in: area.text, selected: invalid) == nil, "accepted negative range")
        }
      }
    }
    check(host.replaceTextCommand(live[...]), "live replacement lost focus")
    check(area.text == "a🌴az" && area.selectedRange == NSRange(location: 1, length: 3),
      "live replacement must preserve the selection over the new text")
    check(g_posted_texts.count == beforeLive + 1, "refused replacements must not post")
    for case let input as TextInputView in host.views.values {
      input.textInputRetireDelegate()
    }
    check(single.delegate == nil && area.delegate == nil, "an editor kept its delegate")
    _ = window
    print("S2_TEXTAREA_SIM_PASSED")
    exit(0)
  }
}
"#;

#[test]
fn textarea_shared_protocol_ime_readonly_and_w1_seeds_on_simulator_1245_s2() {
    let root = repo_root();
    let field_src = fs::read_to_string(root.join("apple/swift/Field.swift")).unwrap();
    let events = fs::read_to_string(root.join("apple/swift/FieldEvents.swift")).unwrap();
    let without_events = field_src;
    let field_src = format!("{without_events}\n{events}");
    let insets = fs::read_to_string(root.join("apple/swift/InsetTextField.swift")).unwrap();
    let growing = fs::read_to_string(root.join("apple/swift/GrowingTextArea.swift")).unwrap();
    let area_src = format!(
        "{}\n{insets}\n{growing}",
        fs::read_to_string(root.join("apple/swift/TextArea.swift")).unwrap()
    );
    let menu = concat!(
        include_str!("../../selection/MarkdownEdit.swift"),
        include_str!("../../swift/MarkdownMenu.swift")
    );
    let area_src = format!("{area_src}\ntypealias MarkdownTextAreaBase = GrowingTextArea\n{menu}");

    let tmp = tempfile::tempdir().unwrap();
    let field_path = tmp.path().join("Field.swift");
    let area_path = tmp.path().join("TextArea.swift");
    let harness_path = tmp.path().join("Harness.swift");
    let bin = tmp.path().join("s2_textarea_bin");

    fs::write(&field_path, &field_src).unwrap();
    fs::write(&area_path, &area_src).unwrap();
    let commands = [
        include_str!("../../selection/TextReplacement.swift"),
        include_str!("../../swift/FieldCommands.swift"),
        include_str!("../../swift/FieldFocus.swift"),
        include_str!("../../swift/ReplaceText.swift"),
        include_str!("../../swift/SelectEditorText.swift"),
    ]
    .join("\n");
    let glass = include_str!("../../glass/GlassHost.swift");
    let effect = &glass[glass.find("private final class GlassEffectView").unwrap()
        ..glass.find("/// Opt-in UIKit").unwrap()];
    let install = &glass[glass.find("let ev = GlassEffectView(effect: nil)").unwrap()
        ..glass.find("entry = Entry(effectView: ev").unwrap()];
    let harness = format!(
        r#"{TEXTAREA_HARNESS_SWIFT}
{commands}
{effect}
@MainActor private func installMaterial(_ hostView: UIView) -> UIVisualEffectView {{
    let isGroup = false
    let id: UInt32 = 8
    {install}
    return ev
}}"#
    );
    fs::write(&harness_path, &harness).unwrap();

    let defines = [
        "FIELD",
        "FIELD_POLICY",
        "FIELD_INPUT",
        "FIELD_CHANGE",
        "CAPTURED_SHOWN",
        "CANVAS_FIELD_EVENTS",
        "SCROLL",
    ];
    compile_swift(&[&field_path, &area_path, &harness_path], &defines, &bin);

    let core_bin = tmp.path().join("s2_textarea_core");
    let core = &defines[..defines.len() - 2];
    compile_swift(&[&field_path, &area_path, &harness_path], core, &core_bin);

    // Omitting the selected event source leaves the unobserved editor's no-op in place.
    let unobserved = tmp.path().join("Unobserved.swift");
    let unobserved_bin = tmp.path().join("s2_textarea_unobserved");
    fs::write(&unobserved, without_events).unwrap();
    compile_swift(
        &[&unobserved, &area_path, &harness_path],
        core,
        &unobserved_bin,
    );

    // Canonical equivalence is correct for a display write, but cannot identify a delivered edit.
    let spelling = field_src.replacen(
        "guard delivered?.utf8.elementsEqual(live.utf8) != false else { return }",
        "guard delivered == nil || delivered == live else { return }",
        1,
    );
    assert_ne!(spelling, field_src);
    let spelling_path = tmp.path().join("FieldSpelling.swift");
    let spelling_bin = tmp.path().join("s2_textarea_spelling");
    fs::write(&spelling_path, spelling).unwrap();
    compile_swift(
        &[&spelling_path, &area_path, &harness_path],
        &defines,
        &spelling_bin,
    );

    // W1 negative control 1: bypassing the `input.markedTextRange != nil` IME guard in Field.swift
    // MUST fail the active IME composition test.
    let seeded_ime = field_src.replacen("if input.markedTextRange != nil {", "if false {", 1);
    assert_ne!(
        seeded_ime, field_src,
        "W1 IME composition guard anchor must exist in Field.swift"
    );
    let seed_ime_path = tmp.path().join("FieldSeedIme.swift");
    let seed_ime_bin = tmp.path().join("s2_textarea_seed_ime");
    fs::write(&seed_ime_path, &seeded_ime).unwrap();
    compile_swift(
        &[&seed_ime_path, &area_path, &harness_path],
        &defines,
        &seed_ime_bin,
    );

    // W1 negative control 2: ignoring `readonly` in TextArea.swift `textInputApplyEnabled`
    // MUST fail the readonly `isEditable == false` check.
    let seeded_ro = area_src.replacen(
        "let canEdit = enabled && editable && !readonly",
        "let canEdit = enabled && editable",
        1,
    );
    assert_ne!(
        seeded_ro, area_src,
        "W1 readonly anchor must exist in TextArea.swift"
    );
    let seed_ro_path = tmp.path().join("TextAreaSeedRo.swift");
    let seed_ro_bin = tmp.path().join("s2_textarea_seed_ro");
    fs::write(&seed_ro_path, &seeded_ro).unwrap();
    compile_swift(
        &[&field_path, &seed_ro_path, &harness_path],
        &defines,
        &seed_ro_bin,
    );

    let seed_traits = tmp.path().join("TextAreaSeedTraits.swift");
    let traits_bin = tmp.path().join("s2_textarea_seed_traits");
    let overwritten = area_src.replace(
        "area.sceneTraits = traits",
        "area.accessibilityTraits = traits",
    );
    assert_ne!(overwritten, area_src);
    fs::write(&seed_traits, overwritten).unwrap();
    compile_swift(
        &[&field_path, &seed_traits, &harness_path],
        &defines,
        &traits_bin,
    );

    let captured = harness.replace(
        "hostView.insertSubview(ev, at: 0)",
        "let children = hostView.subviews\n      hostView.insertSubview(ev, at: 0)\n      for child in children { ev.contentView.addSubview(child) }",
    );
    let drifting = harness.replace("effect.frame = editor.bounds", "_ = effect");
    let retired = harness.replace("views[id] === editor, ", "");
    let selection = field_src.replace("revealInputCaret(field)", "");
    assert_ne!(selection, field_src);
    let missed = tmp.path().join("missed_selection");
    let source = tmp.path().join("MissingSelection.swift");
    fs::write(&source, selection).unwrap();
    compile_swift(&[&source, &area_path, &harness_path], &defines, &missed);
    let mut failures = vec![(missed, "selection waited for a keystroke")];
    for (name, source, reason) in [
        (
            "retired",
            retired,
            "selection reached a field retired during focus",
        ),
        ("captured", captured, "material captured editor content"),
        (
            "drifting",
            drifting,
            "the material scrolled with the editor",
        ),
    ] {
        assert_ne!(source, harness);
        let binary = tmp.path().join(name);
        fs::write(&harness_path, source).unwrap();
        compile_swift(&[&field_path, &area_path, &harness_path], core, &binary);
        failures.push((binary, reason));
    }

    let Some(sim) = acquire_simulator() else {
        eprintln!("no iOS Simulator runtime available; verified compilation only");
        return;
    };

    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("S2_TEXTAREA_SIM_PASSED"),
        "S2 TextArea simulator probe failed:\nstatus={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        res.status
    );

    let core = run_on_sim(&sim, &core_bin);
    assert!(
        core.status.success()
            && String::from_utf8_lossy(&core.stdout).contains("S2_TEXTAREA_SIM_PASSED"),
        "Core editor callbacks failed: {}",
        String::from_utf8_lossy(&core.stderr)
    );

    for (binary, reason) in failures {
        let failure = run_on_sim(&sim, &binary);
        let stderr = String::from_utf8_lossy(&failure.stderr);
        assert!(
            !failure.status.success() && stderr.contains(reason),
            "{reason}: {stderr}"
        );
    }

    let missing = run_on_sim(&sim, &unobserved_bin);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr)
        .contains("single-line field must deliver only the subscribed focus event"));

    let traits = run_on_sim(&sim, &traits_bin);
    assert!(!traits.status.success());
    assert!(String::from_utf8_lossy(&traits.stderr).contains("scene replaced native editor traits"));

    let spelling = run_on_sim(&sim, &spelling_bin);
    assert!(!spelling.status.success());
    assert!(String::from_utf8_lossy(&spelling.stderr).contains("a newer spelling was overwritten"));

    let res_ime = run_on_sim(&sim, &seed_ime_bin);
    assert!(
        !res_ime.status.success(),
        "W1 negative control 1 (bypassing IME markedTextRange guard) MUST fail"
    );
    let ime_err = String::from_utf8_lossy(&res_ime.stderr);
    assert!(
        ime_err.contains("IME markedTextRange != nil MUST block engine overwrite"),
        "unexpected W1 IME seed stderr: {ime_err}"
    );

    let res_ro = run_on_sim(&sim, &seed_ro_bin);
    assert!(
        !res_ro.status.success(),
        "W1 negative control 2 (ignoring readonly on UITextView.isEditable) MUST fail"
    );
    let ro_err = String::from_utf8_lossy(&res_ro.stderr);
    assert!(
        ro_err.contains("readonly textarea must set UITextView.isEditable = false"),
        "unexpected W1 readonly seed stderr: {ro_err}"
    );
}
