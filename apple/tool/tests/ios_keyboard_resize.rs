#![cfg(target_os = "macos")]

//! Automated iOS Simulator regression test for opt-in software keyboard viewport resize:
//! compiles production `apple/swift/App.swift`, `apple/swift/KeyboardHost.swift`, and
//! `apple/swift/FoldHost.swift` for `iphonesimulator` and verifies that `KeyboardHost`
//! observes UIKit keyboard notifications (`keyboardWillChangeFrameNotification`,
//! `keyboardWillShowNotification`, `keyboardWillHideNotification`), handles the first-open
//! `keyboardLayoutGuide` race via `laidOutMinY`, resizes `SessionView` for both
//! `viewport-fit="cover"` and safe-area layouts, handles offset windows and wrapped views,
//! restores full height on dismiss even when `keyboardLayoutGuide.layoutFrame` lags, reveals carets
//! beside floating keyboards, avoids redundant relayout on duplicate notifications (`P1`), keeps
//! `FoldHost.sampleKeyboardHeight` aligned with `ScreenController` (`P11`), releases without
//! retain cycles, and leaves apps without `KeyboardHost.swift` at zero `KeyboardHost` symbols (`P9`).

use exact_apple_tool::simulator::Simulator;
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

const KEYBOARD_LINKS_SWIFT: &str = r#"
import UIKit

@MainActor @inline(__always) func prepareKeyboardHost(_ screen: ScreenController) {
  KeyboardHost.ensure(on: screen) { view in
    view.rested.append(FoldHost.sampleKeyboardHeight(of: view))
  }
}
@MainActor @inline(__always) func recordKeyboardLayout(_ screen: ScreenController, _ base: CGRect, _ minY: CGFloat?) {
  KeyboardHost.recordLayout(on: screen, base: base, minY: minY)
}
@MainActor @inline(__always) func observedKeyboardOverlap(_ host: UIView) -> CGRect? {
  KeyboardHost.overlapRect(in: host)
}
"#;

const KEYBOARD_RESIZE_HARNESS_SWIFT: &str = r#"
import Foundation
import UIKit

typealias LaunchAppDelegate = UIResponder
typealias LaunchScreen = UIViewController
func observeLaunchForeground(_ screen: ScreenController) {}
func prepareAppTransport(_ screen: ScreenController) {}
func installAppTransport(_ screen: ScreenController, _ view: SessionView) {}

struct ExactSafeAreaInsets {
  var top: Float = 0; var right: Float = 0; var bottom: Float = 0; var left: Float = 0
}
struct ExactLayoutRegions {
  var present: Bool = false
  var edges: (
    (Float, Float, Float, Float),
    (Float, Float, Float, Float),
    (Float, Float, Float, Float),
    (Float, Float, Float, Float),
    (Float, Float, Float, Float)
  ) = ((0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0), (0, 0, 0, 0))
}
struct ExactSegmentRect { var x: Float = 0; var y: Float = 0; var width: Float = 0; var height: Float = 0 }
struct ExactViewportFold {
  var posture: UInt8 = 0; var cols: UInt8 = 1; var rows: UInt8 = 1
  var separating: Bool = false; var segment_count: UInt8 = 0
  var hinge_x: Float = 0; var hinge_w: Float = 0; var hinge_y: Float = 0; var hinge_h: Float = 0
  var segments: (ExactSegmentRect, ExactSegmentRect, ExactSegmentRect, ExactSegmentRect) = (
    ExactSegmentRect(), ExactSegmentRect(), ExactSegmentRect(), ExactSegmentRect()
  )
}
struct ExactViewportSample {
  var width: Float; var height: Float; var font: Float
  var safe_area: ExactSafeAreaInsets; var regions: ExactLayoutRegions
  var keyboard_height: Float; var fold: ExactViewportFold
  var preferences: UInt32 = 0
}
struct ExactColumnRect { var column: UInt32 = 0; var x_px: Float = 0; var width_px: Float = 0; var visible: Bool = false }
struct ExactNativeBand {}
func exact_session_resize_placed_chain(
  _ session: UnsafeMutableRawPointer?, _ sample: UnsafePointer<ExactViewportSample>?, _ gap: Float,
  _ bands: UnsafePointer<ExactNativeBand>?, _ count: Int
) -> Int32 { fatalError("keyboard-only plan sent a native hierarchy") }
func exact_session_resize_placed(
  _ session: UnsafeMutableRawPointer?, _ sample: UnsafePointer<ExactViewportSample>?, _ gap: Float
) -> Int32 {
  guard let sample, gap >= 0 && gap <= sample.pointee.keyboard_height else { return -1 }
  return 1
}
func exact_session_column_rects(
  _ session: UnsafeMutableRawPointer?, _ out: UnsafeMutablePointer<ExactColumnRect>?, _ cap: Int
) -> Int { 0 }

final class FakeKeyboardGuide: UIKeyboardLayoutGuide {
  var overrideFrame: CGRect = .zero
  override var layoutFrame: CGRect { overrideFrame }
}

final class FakeSafeAreaGuide: UILayoutGuide {
  var overrideFrame: CGRect = .zero
  override var layoutFrame: CGRect { overrideFrame }
}

final class FakeRootView: UIView {
  let fakeKeyboard = FakeKeyboardGuide()
  let fakeSafeArea = FakeSafeAreaGuide()
  var guideReady = true
  var overrideSafeAreaInsets = UIEdgeInsets(top: 59, left: 0, bottom: 34, right: 0)
  override var safeAreaInsets: UIEdgeInsets { overrideSafeAreaInsets }
  override var safeAreaLayoutGuide: UILayoutGuide {
    fakeSafeArea.overrideFrame = guideReady ? bounds.inset(by: overrideSafeAreaInsets) : .zero
    return fakeSafeArea
  }
  override var keyboardLayoutGuide: UIKeyboardLayoutGuide { fakeKeyboard }
}

#if VIEWPORT
struct ExactSceneAcknowledgement { let revision: UInt64 }
enum SceneFlag {
  static let disabled = 1
  static let autofocus = 2
}
enum SceneKind: UInt32 { case field }
struct ExactSceneNode {
  var node: UInt32 = 7
  var flags = SceneFlag.autofocus
  var kind = SceneKind.field.rawValue
  var generation: UInt32 = 1
}
struct FocusScene {
  var generation: UInt32 = 1
  var flags = 0
  var blocked = false
  func node(_ id: UInt32) -> FocusScene? { id == 7 ? self : nil }
  func fieldInert(_ id: UInt32) -> Bool { blocked }
}
@MainActor protocol TextInputView: UIView {
  var textInputHost: SessionView? { get }
  var textInputIsEnabled: Bool { get }
}
@MainActor final class SearchEvents {
  static let key = unsafeBitCast(SearchEvents.self, to: UnsafeRawPointer.self)
  weak var editor: UISearchTextField?
  weak var host: SessionView?
  let id: UInt32 = 7
  func current(_ bar: UISearchBar) -> SessionView? {
    guard let host, let editor, host.views[id] === editor else { return nil }
    return host
  }
}
final class HeaderSearch: UISearchController {
  override var isActive: Bool {
    get { openSearch }
    set { openSearch = newValue }
  }
  var openSearch = true
  let events = SearchEvents()
}
final class SearchEditor: UISearchTextField, TextInputView {
  var textInputHost: SessionView? { searchFieldOwner(self) }
  var textInputIsEnabled: Bool { true }
  var editingNow = true
  var attempts = 0
  override var isFirstResponder: Bool { editingNow }
  override func becomeFirstResponder() -> Bool {
    attempts += 1
    editingNow = true
    return true
  }
  var dismissed = false
  override func endEditing(_ force: Bool) -> Bool {
    dismissed = true
    return true
  }
}
final class EditorContainer: UIView {
  override var isFirstResponder: Bool { subviews.first?.isFirstResponder == true }
}
final class CommandField: UITextField, TextInputView {
  weak var textInputHost: SessionView?
  var mockEditing = false
  override var isFirstResponder: Bool { mockEditing }
  override func endEditing(_ force: Bool) -> Bool {
    textInputHost?.calls.append(force ? "forced" : "editor blur")
    return true
  }
  var textInputIsEnabled: Bool { isEnabled }
  override var canBecomeFirstResponder: Bool { true }
  override func becomeFirstResponder() -> Bool {
    textInputHost?.calls.append("focus")
    return true
  }
}
typealias Receive = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void
func takeFieldCommands(_ owner: UnsafeMutableRawPointer, _ buffer: UnsafeMutableRawPointer, _ receive: Receive) -> UInt32 {
  receive(buffer, 2, 7)
  receive(buffer, 3, 0)
  return 2
}
func acknowledgeFieldCommands(_ owner: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement, _ buffer: UnsafeMutableRawPointer, _ receive: Receive) -> UInt32 {
  switch ack.revision {
  case 9: receive(buffer, 2, 7)
  case 10: receive(buffer, 3, 0)
  case 11: receive(buffer, 60, 7)
  default: return 0
  }
  return 1
}
#endif

final class SessionView: UIView {
  #if VIEWPORT
    var rotatingFrom: CGSize?
    let session = UnsafeMutableRawPointer(bitPattern: 1)
    var views: [UInt32: UIView] = [:]
    struct Insets {
      struct Contribution { var keyboard = true }
      var applied: [UInt32: Contribution] = [:]
    }
    var scrollInsets = Insets()
    var snapshot: FocusScene? = FocusScene()
    func textInputPermitsEdit(_ input: UITextField) -> Bool { input.isEnabled }
    var calls: [String] = []
    override func endEditing(_ force: Bool) -> Bool {
      calls.append(force ? "forced" : "blur")
      return true
    }
  #endif
  let identity: UInt64
  var viewportCover = true
  var mockFocus = false
  override var isFirstResponder: Bool { mockFocus }
  var rested: [Float] = []
  var resizeCount = 0
  var lastResize: CGRect = .zero
  init(
    frame: CGRect, identity: UInt64, openAtCreation: Bool = true,
    exactApp: UnsafeMutableRawPointer? = nil, isPrimary: Bool = true, rooted: Bool = false
  ) {
    self.identity = identity
    super.init(frame: frame)
  }
  required init?(coder: NSCoder) { fatalError("unused") }
  func resize(_ frame: CGRect) -> Bool {
    resizeCount += 1
    lastResize = frame
    self.frame = frame
    return true
  }
  func scheduleViewportUpdate() {}
  func open(_ location: String, launching: Bool = false) {}
  func dispose() {}
  func exportWindowRestorationActivity() -> NSUserActivity? { nil }
  func restoreWindowActivity(_ activity: NSUserActivity) -> Bool { false }
  func syncWindowAuthFence() {}
  func isWindowAtURL(_ url: String) -> Bool { false }
}

final class KeyboardField: UITextField {
  var mockEditing = false
  override var isFirstResponder: Bool { mockEditing }
}

final class ActiveNote: UITextView {
  override var isFirstResponder: Bool { true }
}

final class KeyboardWindow: UIWindow {
  var current = true
  override var isKeyWindow: Bool { current }
}

@main
@MainActor
struct KeyboardResizeMain {
  static func check(_ cond: Bool, _ msg: String) {
    if !cond {
      fputs("FAIL: \(msg)\n", stderr)
      exit(2)
    }
  }

  // A marker after the notification also lets us check that an ignored completion stayed silent.
  static func finishQueuedWork() {
    var finished = false
    DispatchQueue.main.async { finished = true }
    let deadline = Date().addingTimeInterval(2)
    while !finished && Date() < deadline {
      RunLoop.main.run(mode: .default, before: deadline)
    }
    check(finished, "keyboard completion queue did not drain")
  }

  static func postKeyboard(_ name: Notification.Name, screenRect: CGRect?) {
    var info: [AnyHashable: Any] = [:]
    if let screenRect {
      info[UIResponder.keyboardFrameEndUserInfoKey] = NSValue(cgRect: screenRect)
    }
    NotificationCenter.default.post(name: name, object: nil, userInfo: info)
    if name == UIResponder.keyboardDidHideNotification || name == UIResponder.keyboardDidShowNotification
        || name == UIResponder.keyboardDidChangeFrameNotification {
      finishQueuedWork()
    }
  }

  static func main() {
    let controller = ScreenController()
    let root = FakeRootView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 810, width: 390, height: 34)
    controller.view = root

    let window = KeyboardWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
    window.rootViewController = controller
    window.isHidden = false
    window.layoutIfNeeded()

    let session = SessionView(frame: root.bounds, identity: 1)
    session.mockFocus = true
    session.viewportCover = true
    controller.sessions = [session]
    root.addSubview(session)
    root.setNeedsLayout()
    root.layoutIfNeeded()

    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "initial cover=true frame must be full-bleed (390x844); got \(session.lastResize)"
    )
    check(
      FoldHost.sampleKeyboardHeight(of: session) == 0,
      "initial FoldHost keyboardHeight must be 0; got \(FoldHost.sampleKeyboardHeight(of: session))"
    )

    #if VIEWPORT
      let editor = CommandField()
      editor.textInputHost = session
      editor.tag = 7
      session.views[7] = editor
      session.addSubview(editor)
      let owner = session.session!
      let accepted = ExactSceneAcknowledgement(revision: 9)
      var candidates: [UInt32] = []
      let first = ExactSceneNode()
      session.collectAutofocus(first, replacing: first, into: &candidates)
      session.collectAutofocus(ExactSceneNode(flags: 0), replacing: nil, into: &candidates)
      check(candidates.isEmpty, "retained and unmarked fields cannot recapture focus")
      session.collectAutofocus(first, replacing: nil, into: &candidates)
      check(candidates == [7], "fresh editor requests focus")
      session.applyAutofocus(candidates, owner: owner)
      check(session.calls.isEmpty, "autofocus cannot displace the existing responder")
      session.mockFocus = false
      session.applyAutofocus(candidates, owner: UnsafeMutableRawPointer(bitPattern: 2)!)
      check(session.calls.isEmpty, "stale owner cannot take focus")
      editor.removeFromSuperview()
      session.snapshot?.flags = SceneFlag.autofocus
      session.applyAutofocus(candidates, owner: owner)
      check(session.calls.isEmpty, "a detached field cannot take focus")
      session.addSubview(editor)
      finishQueuedWork()
      check(session.calls == ["focus"], "a newly presented editor must focus on attachment")
      session.calls.removeAll()
      editor.removeFromSuperview()
      session.applyAutofocus(candidates, owner: owner)
      session.snapshot?.generation = 2
      session.addSubview(editor)
      finishQueuedWork()
      check(session.calls.isEmpty, "a replacement generation cannot inherit a focus request")
      for revision: UInt64 in [10, 11] {
        editor.removeFromSuperview()
        session.applyAutofocus(candidates, owner: owner)
        let request = ExactSceneAcknowledgement(revision: revision)
        check(session.applyFieldCommands(owner, request), "missing explicit editor request")
        session.addSubview(editor)
        finishQueuedWork()
        check(session.calls.isEmpty, "dismissal or selection must cancel focus before attachment")
      }
      editor.removeFromSuperview()
      session.applyAutofocus(candidates, owner: owner)
      session.addSubview(editor)
      session.mockFocus = true
      finishQueuedWork()
      check(session.calls.isEmpty, "a responder acquired before the retry keeps focus")
      session.mockFocus = false
      session.snapshot?.flags = 0
      candidates.removeAll()
      session.collectAutofocus(ExactSceneNode(generation: 2), replacing: first, into: &candidates)
      session.applyAutofocus([8] + candidates + candidates, owner: owner)
      check(session.calls == ["focus"], "new generation focuses the first eligible field once")
      session.mockFocus = true
      session.calls.removeAll()
      check(session.applyFieldCommands(owner, nil), "explicit requests override autofocus")
      check(session.calls == ["focus", "blur"], "command-only order and local dismissal")
      session.applyFieldCommands(owner, accepted)
      check(session.calls == ["focus", "blur", "focus"], "focus newly acknowledged editor")
      session.calls.removeAll()
      session.applyFieldCommands(UnsafeMutableRawPointer(bitPattern: 2)!, nil)
      session.applyFieldCommands(owner, ExactSceneAcknowledgement(revision: 8))
      session.snapshot?.blocked = true
      session.applyFieldCommands(owner, accepted)
      session.snapshot?.blocked = false
      session.snapshot?.flags = SceneFlag.disabled
      session.applyFieldCommands(owner, accepted)
      session.snapshot?.flags = 0
      window.current = false
      session.applyFieldCommands(owner, accepted)
      window.current = true
      editor.removeFromSuperview()
      session.applyFieldCommands(owner, accepted)
      check(session.calls.isEmpty, "reject stale, inert, disabled, inactive and detached targets")
      session.views = [:]
    #endif

    // 1. First-open race: UIKit updates keyboardLayoutGuide.layoutFrame to the open rect (508)
    //    WITHOUT triggering viewDidLayoutSubviews before the first keyboardWillChangeFrameNotification
    //    arrives. KeyboardHost must compare against laidOutMinY and still shrink SessionView to 508.
    let openRect = CGRect(x: 0, y: 508, width: 390, height: 336)
    root.fakeKeyboard.overrideFrame = openRect
    postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 508),
      "first-open keyboardWillChangeFrameNotification must shrink cover=true SessionView to height 508 even when keyboardLayoutGuide already moved; got \(session.lastResize)"
    )
    check(
      FoldHost.sampleKeyboardHeight(of: session) == 336,
      "FoldHost.sampleKeyboardHeight must report 336 when keyboard opens; got \(FoldHost.sampleKeyboardHeight(of: session))"
    )

    check(session.rested.isEmpty, "motion must not announce a resting height")
    postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: .zero)
    check(session.rested.isEmpty, "stale completion must be ignored")
    NotificationCenter.default.post(name: UIResponder.keyboardWillChangeFrameNotification, object: nil,
      userInfo: [UIResponder.keyboardIsLocalUserInfoKey: false,
                 UIResponder.keyboardFrameEndUserInfoKey: NSValue(cgRect: CGRect.zero)])
    check(FoldHost.sampleKeyboardHeight(of: session) == 336, "nonlocal frame replaced pending height")
    postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
    postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
    check(session.rested == [336], "one completion must see the placed height")
    postKeyboard(UIResponder.keyboardWillShowNotification, screenRect: openRect)
    window.current = false
    postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
    check(session.rested == [336], "inactive window must not receive a completion")
    window.current = true
    postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
    check(session.rested == [336], "inactive completion cannot revive on reactivation")
    postKeyboard(UIResponder.keyboardWillShowNotification, screenRect: openRect)
    NotificationCenter.default.post(name: UIWindow.didResignKeyNotification, object: window)
    postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
    check(session.rested == [336], "a key-window change must expire the pending completion")
    postKeyboard(UIResponder.keyboardWillShowNotification, screenRect: openRect)
    let replacement = SessionView(frame: root.bounds, identity: 2)
    root.addSubview(replacement)
    controller.sessions = [replacement]
    postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
    check(replacement.rested.isEmpty && session.rested == [336], "completion cannot change sessions")
    controller.sessions = [session]
    replacement.removeFromSuperview()

    // 1b. Independent controller where keyboardLayoutGuide stays closed at 34pt safe area while
    //     keyboardWillChangeFrameNotification delivers openRect: must still shrink to 508.
    do {
      let c2 = ScreenController()
      let r2 = FakeRootView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
      r2.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 810, width: 390, height: 34)
      c2.view = r2
      let w2 = KeyboardWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
      w2.rootViewController = c2
      w2.isHidden = false
      w2.layoutIfNeeded()
      let s2 = SessionView(frame: r2.bounds, identity: 2)
      s2.viewportCover = true
      c2.sessions = [s2]
      r2.addSubview(s2)
      r2.setNeedsLayout()
      r2.layoutIfNeeded()
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      check(
        s2.lastResize == CGRect(x: 0, y: 0, width: 390, height: 508),
        "keyboardWillChangeFrameNotification must shrink cover=true SessionView to height 508; got \(s2.lastResize)"
      )
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      check(s2.rested.isEmpty, "second key window without focus must only receive placement")
      session.mockFocus = false
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      check(session.lastResize.height == 844, "keyboardWillHideNotification must restore full height in the editing window")
      postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: nil)
      check(s2.rested.isEmpty && session.rested.suffix(2) == [336, 0], "dismissal belongs to the editing window")
      session.mockFocus = true
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      let field = KeyboardField()
      let second = KeyboardField()
      s2.addSubview(field)
      s2.addSubview(second)
      session.mockFocus = false
      field.mockEditing = true
      NotificationCenter.default.post(name: UITextField.textDidBeginEditingNotification, object: field)
      let moved = CGRect(x: 0, y: 490, width: 390, height: 354)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: moved)
      field.mockEditing = false
      second.mockEditing = true
      NotificationCenter.default.post(name: UITextField.textDidBeginEditingNotification, object: second)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: moved)
      check(s2.rested == [354], "changing fields within one session must preserve a pending height")
      second.mockEditing = false
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: nil)
      check(session.rested == [336, 336, 0, 336] && s2.rested == [354, 0], "dismissal after a cross-window transfer belongs only to the new editor")
      // A round trip with unchanged geometry still transfers dismissal ownership.
      session.rested.removeAll()
      let home = KeyboardField()
      session.addSubview(home)
      func focus(_ input: KeyboardField) {
        home.mockEditing = input === home
        field.mockEditing = input === field
        NotificationCenter.default.post(name: UITextField.textDidBeginEditingNotification, object: input)
      }
      focus(home)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
      focus(field)
      focus(home)
      home.mockEditing = false
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: nil)
      focus(home)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
      check(session.rested == [336, 0, 336] && s2.rested == [354, 0], "focus returning without a frame change must receive dismissal and reopening")
      session.rested.removeAll()
      home.removeFromSuperview()
      session.mockFocus = true
      #if VIEWPORT
        session.views[7] = editor
        r2.addSubview(editor)
        session.applyFieldCommands(owner, accepted)
        check(session.calls.isEmpty, "an editor in another key window cannot receive focus")
        editor.removeFromSuperview()
        session.views.removeAll()
      #endif
      w2.isHidden = true
      w2.rootViewController = nil
    }

    // Focus transfers without an intervening hide. Both sessions stay mounted.
    do {
      let next = SessionView(frame: root.bounds, identity: 3)
      root.addSubview(next)
      controller.sessions = [session, next]
      session.mockFocus = false
      next.mockFocus = true
      let other = CGRect(x: 0, y: 490, width: 390, height: 354)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: other)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: other)
      let mid = CGRect(x: 0, y: 604, width: 390, height: 354)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: mid)
      next.mockFocus = false
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: mid)
      check(next.rested == [354], "resignation during a transition must silence its positive completion")
      let partial = CGRect(x: 0, y: 704, width: 390, height: 354)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: partial)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: partial)
      check(next.rested == [354], "resigned editor cannot receive a partial height")
      let outside = CGRect(x: 0, y: 844, width: 390, height: 354)
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: outside)
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: outside)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: outside)
      postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: outside)
      check(next.rested == [354, 0] && session.rested.isEmpty, "new editor must own the new height and dismissal")
      controller.sessions = [session]
      next.removeFromSuperview()
      session.mockFocus = true
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
    }

    #if VIEWPORT
      // UIKit presents the editor outside the session subtree, in the same window.
      session.mockFocus = false
      let presented = EditorContainer(frame: root.bounds)
      root.addSubview(presented)
      presented.addSubview(editor)
      session.views[7] = editor
      editor.mockEditing = true
      let peer = SessionView(frame: root.bounds, identity: 4)
      root.addSubview(peer)
      controller.sessions = [peer, session]
      check(KeyboardHost.firstResponder(in: window) === editor, "a forwarding container must yield its editor")
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      NotificationCenter.default.post(name: UITextField.textDidBeginEditingNotification, object: editor)
      postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
      check(session.rested == [336] && peer.rested.isEmpty, "presented editor must own the settled height")
      peer.applyFieldCommands(peer.session!, nil)
      check(session.calls.isEmpty, "a different session cannot dismiss a presented editor")
      window.current = false
      session.applyFieldCommands(owner, nil)
      window.current = true
      check(session.calls.isEmpty, "an inactive window cannot dismiss a presented editor")
      editor.mockEditing = false
      editor.tag = 8
      session.applyFieldCommands(owner, nil)
      editor.tag = 7
      check(session.calls.isEmpty, "a different node tag cannot receive field commands")
      session.applyEditorCommand(2, 7)
      editor.mockEditing = true
      session.applyFieldCommands(owner, nil)
      check(session.calls == ["focus", "editor blur"], "presented editor must receive focus and local dismissal")
      session.calls.removeAll()
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      session.views[7] = CommandField()
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      check(session.rested == [336], "a replaced editor cannot confirm a pending height")
      session.applyFieldCommands(owner, nil)
      check(session.calls.isEmpty, "a retired editor cannot receive dismissal")
      session.views.removeAll()
      editor.mockEditing = false
      editor.removeFromSuperview()
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: nil)
      check(session.rested == [336, 0] && peer.rested.isEmpty, "removing a presented editor retains its dismissal")
      session.rested.removeAll()
      // An expanding search bar can keep its old field mounted through the
      // keyboard completion. The replacement owns the same node number.
      let search = SearchEditor()
      session.addSubview(search)
      check(KeyboardHost.owns(search, in: session), "unbound search uses ordinary ancestry")
      let searchController = HeaderSearch(searchResultsController: nil)
      let binding = searchController.events
      binding.host = session
      binding.editor = search
      search.tag = Int(binding.id)
      session.views[binding.id] = search
      objc_setAssociatedObject(search, SearchEvents.key, binding, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
      let page = UIViewController()
      let nav = UINavigationController(rootViewController: page)
      page.navigationItem.searchController = searchController
      nav.view.addSubview(search)
      check(floatingSearchEditor(nav) === search, "floating field missing from accessibility")
      search.accessibilityElementsHidden = true
      check(floatingSearchEditor(nav) == nil, "covered editor remained accessible")
      search.accessibilityElementsHidden = false
      let searchWrapper = UIView()
      nav.view.addSubview(searchWrapper)
      searchWrapper.addSubview(search)
      searchWrapper.isHidden = true
      check(floatingSearchEditor(nav) == nil, "hidden search container leaked the editor")
      searchWrapper.isHidden = false
      check(floatingSearchEditor(nav) === search, "visible container lost the editor")
      nav.navigationBar.addSubview(search)
      check(floatingSearchEditor(nav) == nil, "navigation bar published the editor twice")
      nav.view.addSubview(search)
      session.views.removeValue(forKey: binding.id)
      check(floatingSearchEditor(nav) == nil, "retired field remained accessible")
      session.views[binding.id] = search
      session.addSubview(search)
      func moveSidebar(_ change: () -> Void) {
        preserveSidebarEdit(nav)
        search.editingNow = false
        change()
        finishQueuedWork()
      }
      moveSidebar {}
      check(search.editingNow && search.attempts == 1, "moving the sidebar ended an active edit")
      moveSidebar { search.editingNow = true }
      check(search.attempts == 1, "duplicated native focus")
      moveSidebar { searchController.openSearch = false }
      searchController.openSearch = true
      moveSidebar {}
      check(!search.editingNow, "a dismissed search reopened on the next move")
      search.editingNow = true
      moveSidebar { peer.mockFocus = true }
      peer.mockFocus = false
      check(!search.editingNow, "sidebar took focus from another editor")
      search.editingNow = true
      moveSidebar { session.views.removeValue(forKey: binding.id) }
      session.views[binding.id] = search
      check(!search.editingNow, "sidebar revived a retired field")
      search.editingNow = true
      moveSidebar { search.isEnabled = false }
      search.isEnabled = true
      check(!search.editingNow, "sidebar resumed disabled input")
      search.editingNow = true
      moveSidebar { window.current = false }
      window.current = true
      check(!search.editingNow, "inactive window restored an edit")
      // An active search can continue with a new toolbar field. A UITextRange
      // from the previous input cannot identify a selection in its replacement.
      let nextField = SearchEditor()
      session.addSubview(nextField)
      nextField.editingNow = false
      search.editingNow = true
      search.text = "🌲Alps"
      nextField.text = search.text
      let start = search.position(from: search.beginningOfDocument, offset: 2)!
      let end = search.position(from: search.beginningOfDocument, offset: 4)!
      search.selectedTextRange = search.textRange(from: start, to: end)
      moveSidebar {
        binding.editor = nextField
        session.views[binding.id] = nextField
      }
      check(nextField.editingNow && !search.editingNow, "replacement field lost the edit")
      check(nextField.selectedTextRange.flatMap { nextField.text(in: $0) } == "Al", "replacement field lost the selection")
      nextField.removeFromSuperview()
      binding.editor = search
      session.views[binding.id] = search
      search.editingNow = true
      NotificationCenter.default.post(name: UITextField.textDidBeginEditingNotification, object: search)
      postKeyboard(UIResponder.keyboardWillShowNotification, screenRect: openRect)
      let replacementSearch = UISearchTextField()
      binding.editor = replacementSearch
      session.views[binding.id] = replacementSearch
      postKeyboard(UIResponder.keyboardDidShowNotification, screenRect: openRect)
      check(session.rested.isEmpty, "retired search cannot regain ownership by ancestry")
      session.applyFieldCommands(owner, nil)
      check(!search.dismissed, "retired search cannot receive blur")
      session.views.removeAll()
      search.removeFromSuperview()
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: nil)
      check(session.rested == [0] && peer.rested.isEmpty, "search replacement retains final dismissal")
      session.rested.removeAll()
      presented.removeFromSuperview()
      peer.removeFromSuperview()
      controller.sessions = [session]
      session.mockFocus = true
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
    #endif

    // 2. Duplicate notification with identical frame must not trigger redundant relayout (P1).
    let countAfterOpen = session.resizeCount
    postKeyboard(UIResponder.keyboardWillShowNotification, screenRect: openRect)
    check(
      session.resizeCount == countAfterOpen,
      "duplicate keyboard notification at same minY must not trigger extra resize (\(session.resizeCount) vs \(countAfterOpen))"
    )

    // 3. Keyboard height grows (e.g., emoji keyboard / predictive bar -> height 376, minY 468).
    let tallerRect = CGRect(x: 0, y: 468, width: 390, height: 376)
    postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: tallerRect)
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 468),
      "taller keyboard frame must shrink SessionView to height 468; got \(session.lastResize)"
    )
    check(
      FoldHost.sampleKeyboardHeight(of: session) == 376,
      "FoldHost.sampleKeyboardHeight must update to 376; got \(FoldHost.sampleKeyboardHeight(of: session))"
    )

    // 3b. Wrapped child view inside root still resolves ScreenController via responder chain.
    let wrapper = FakeRootView(frame: root.bounds)
    wrapper.overrideSafeAreaInsets = root.overrideSafeAreaInsets
    root.addSubview(wrapper)
    check(
      openKeyboardMinY(in: wrapper) == 468,
      "wrapped child view must resolve ScreenController keyboard minY (468); got \(String(describing: openKeyboardMinY(in: wrapper)))"
    )
    wrapper.removeFromSuperview()

    // 4. cover=false while keyboard is open keeps top safe area (59pt) and ends at keyboard minY (468).
    session.viewportCover = false
    controller.fitViewport(session, cover: false)
    check(
      session.lastResize == CGRect(x: 0, y: 59, width: 390, height: 409),
      "cover=false with open keyboard must fit between safe top (59) and kb minY (468); got \(session.lastResize)"
    )

    // 5. Keyboard hides via keyboardWillHideNotification while keyboardLayoutGuide still holds
    //    a stale open rect: ScreenController must restore safe-area height (751) and FoldHost
    //    must report 0 (never reading stale keyboardLayoutGuide).
    root.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 468, width: 390, height: 376)
    postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
    var reported = false
    DispatchQueue.main.async { reported = true }
    NotificationCenter.default.post(name: UIResponder.keyboardDidHideNotification, object: nil)
    check(!reported && session.rested.isEmpty, "synchronous dismissal must wait for the queued viewport")
    finishQueuedWork()
    check(reported, "viewport update must run")
    check(
      session.lastResize == CGRect(x: 0, y: 59, width: 390, height: 751),
      "keyboardWillHideNotification must restore cover=false safe area (751); got \(session.lastResize)"
    )
    check(
      FoldHost.sampleKeyboardHeight(of: session) == 0,
      "FoldHost.sampleKeyboardHeight must return 0 on hide even with stale keyboardLayoutGuide; got \(FoldHost.sampleKeyboardHeight(of: session))"
    )

    check(session.rested == [0], "hide completion must publish zero")

    // 6. cover=true restores full-bleed 844 after offscreen keyboardWillChangeFrameNotification.
    session.viewportCover = true
    postKeyboard(
      UIResponder.keyboardWillChangeFrameNotification,
      screenRect: CGRect(x: 0, y: 508, width: 390, height: 336)
    )
    check(session.lastResize.height == 508, "re-open must shrink cover=true to 508")
    postKeyboard(
      UIResponder.keyboardWillChangeFrameNotification,
      screenRect: CGRect(x: 0, y: 844, width: 390, height: 336)
    )
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "offscreen keyboard frame must restore full-bleed 844; got \(session.lastResize)"
    )

    // A reported docked rectangle can be shallower than the safe band.
    postKeyboard(UIResponder.keyboardWillChangeFrameNotification,
      screenRect: CGRect(x: 0, y: 824, width: 390, height: 20))
    check(session.lastResize.height == 824 && FoldHost.sampleKeyboardHeight(of: session) == 20,
      "a short docked overlap must invalidate layout at fixed window size")
    postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
    check(session.lastResize.height == 844 && FoldHost.sampleKeyboardHeight(of: session) == 0,
      "short overlap must clear on explicit dismissal")

    // 7. Floating keyboard not touching the bottom edge must not clip the viewport.
    postKeyboard(
      UIResponder.keyboardWillChangeFrameNotification,
      screenRect: CGRect(x: 35, y: 300, width: 320, height: 240)
    )
    check(
      session.lastResize == CGRect(x: 0, y: 0, width: 390, height: 844),
      "floating keyboard above bottom edge must leave viewport full-bleed; got \(session.lastResize)"
    )

    // A floating keyboard can touch the bottom of a window without
    // spanning it. Moving it there must not turn it into a bottom band.
    let stableCount = session.resizeCount
    for x: CGFloat in [-90, 70] {
      root.guideReady = x > 0
      postKeyboard(
        UIResponder.keyboardWillChangeFrameNotification,
        screenRect: CGRect(x: x, y: 604, width: 320, height: 240)
      )
      check(
        session.lastResize == root.bounds && session.resizeCount == stableCount
          && FoldHost.sampleKeyboardHeight(of: session) == 0,
        "partial-width keyboard must leave the viewport and fold sample unchanged"
      )
    }

    root.guideReady = true

    // The docked inset can disappear while the keyboard still intersects the window.
    let narrow = CGRect(x: 70, y: 604, width: 320, height: 240)
    for floating in [CGRect(x: 0, y: 300, width: 390, height: 240), narrow] {
      for resignBeforeMove in [true, false] {
        session.rested.removeAll()
        session.mockFocus = true
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
        postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
        session.mockFocus = !resignBeforeMove
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: floating)
        session.mockFocus = false
        postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: floating)
        check(session.lastResize == root.bounds && FoldHost.sampleKeyboardHeight(of: session) == 0
          && session.rested == [336, 0],
          "undocking must clear settled height after resignation, got \(session.rested)")
        postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
        postKeyboard(UIResponder.keyboardDidHideNotification, screenRect: nil)
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
        postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
        check(session.rested == [336, 0], "hide or unfocused redock revived the old recipient")
      }
    }

    session.mockFocus = true
    session.rested.removeAll()
    for frame in [openRect, narrow, openRect] {
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: frame)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: frame)
    }
    check(session.rested == [336, 0, 336], "redock must reacquire the focused session")
    postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: narrow)
    NotificationCenter.default.post(name: UIResponder.keyboardDidChangeFrameNotification, object: nil,
      userInfo: [UIResponder.keyboardFrameEndUserInfoKey: NSValue(cgRect: narrow)])
    postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
    postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: narrow)
    check(session.rested == [336, 0, 336], "redock must cancel queued and late undock completions")

    // 8. Offset window (Split View / Stage Manager): window sits at y=100..800, docked keyboard
    //    at y=700..1024 covers bottom 100pt -> SessionView shrinks from 700 to 600.
    do {
      let splitController = ScreenController()
      let splitRoot = FakeRootView(frame: CGRect(x: 0, y: 0, width: 500, height: 700))
      splitRoot.overrideSafeAreaInsets = .zero
      splitRoot.fakeKeyboard.overrideFrame = CGRect(x: 0, y: 700, width: 500, height: 0)
      splitController.view = splitRoot
      let splitWindow = UIWindow(frame: CGRect(x: 100, y: 100, width: 500, height: 700))
      splitWindow.rootViewController = splitController
      splitWindow.isHidden = false
      splitWindow.layoutIfNeeded()
      let splitSession = SessionView(frame: splitRoot.bounds, identity: 3)
      splitSession.viewportCover = true
      splitController.sessions = [splitSession]
      splitRoot.addSubview(splitSession)
      splitRoot.setNeedsLayout()
      splitRoot.layoutIfNeeded()

      let dockedScreenRect = splitWindow.screen.coordinateSpace.convert(
        CGRect(x: -100, y: 600, width: 1000, height: 324),
        from: splitRoot
      )
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: dockedScreenRect)
      check(
        splitSession.lastResize == CGRect(x: 0, y: 0, width: 500, height: 600),
        "offset window must shrink by bottom overlap (600); got \(splitSession.lastResize)"
      )
      splitWindow.isHidden = true
      splitWindow.rootViewController = nil
    }

    #if SCROLL
      // A tall editor can straddle both edges. UIKit owns the insertion point.
      let noteController = ScreenController()
      let panel = FakeRootView(frame: root.bounds)
      noteController.view = panel
      KeyboardHost.ensure(on: noteController)
      let phone = KeyboardWindow(frame: panel.bounds)
      phone.rootViewController = noteController
      phone.isHidden = false
      let body = SessionView(frame: panel.bounds, identity: 4)
      panel.addSubview(body)
      noteController.sessions = [body]
      final class NoteList: UIScrollView {
        var simulatedDrag = false
        override var isDragging: Bool { simulatedDrag }
      }
      let list = NoteList(frame: panel.bounds)
      list.contentInsetAdjustmentBehavior = .never
      list.contentSize = CGSize(width: 390, height: 1200)
      body.addSubview(list)
      let note = ActiveNote(frame: CGRect(x: 16, y: 570, width: 358, height: 160))
      note.text = "Visible insertion point"
      note.selectedRange = NSRange(location: 7, length: 0)
      list.addSubview(note)
      panel.layoutIfNeeded()
      func caretVisible() -> Bool {
        let caret = note.caretRect(for: note.selectedTextRange!.end)
        return !caret.isEmpty && list.bounds.inset(by: list.adjustedContentInset)
          .contains(note.convert(caret, to: list))
      }
      check(caretVisible(), "the editor must start visible")
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      // The native keyboard can settle before the port receives its inset.
      list.contentInset = UIEdgeInsets(top: 78, left: 0, bottom: 336, right: 0)
      check(!caretVisible(), "the new inset must cover the caret")
      KeyboardHost.revealCaret(in: list, owner: body, previous: nil, clearance: 336)
      check(caretVisible(), "docked keyboard left the insertion point covered")
      let visible = list.bounds.inset(by: list.adjustedContentInset)
      check(visible.contains(note.frame), "a short editor must fit above the keyboard")
      list.contentOffset = .zero
      list.contentInset.bottom = 662
      KeyboardHost.revealCaret(in: list, owner: body, previous: 336, clearance: 662)
      let clip = list.bounds.inset(by: list.adjustedContentInset)
      check(caretVisible() && note.frame.intersection(clip).height == clip.height,
        "a tall editor must expose its caret and fill the available height")
      // Another line can move below the same keyboard without a new inset.
      list.tag = 8
      note.tag = 9
      body.views[8] = list
      body.views[9] = note
      note.text = "One\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight"
      note.selectedRange = NSRange(location: note.text.utf16.count, length: 0)
      note.layoutIfNeeded()
      check(!caretVisible(), "the last line must start below the keyboard")
      let before = list.contentOffset
      revealEditedCaret(note, in: body)
      check(list.contentOffset == before, "an uncovered list followed an edit")
      body.scrollInsets.applied[8] = .init()
      body.views[9] = nil
      revealEditedCaret(note, in: body)
      check(list.contentOffset == before, "a retired editor moved the list")
      body.views[9] = note
      phone.current = false
      revealEditedCaret(note, in: body)
      check(list.contentOffset == before, "an inactive window followed an edit")
      phone.current = true
      revealEditedCaret(note, in: body)
      check(caretVisible(), "typing below the keyboard left the last line covered")
      list.contentOffset = .zero
      panel.setNeedsLayout()
      panel.layoutIfNeeded()
      postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: openRect)
      postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: openRect)
      KeyboardHost.revealCaret(in: list, owner: body, previous: 662, clearance: 662)
      check(list.contentOffset == .zero, "unchanged keyboard reclaimed a manual scroll")
      // A content resize spends the keyboard clearance in the frame.
      body.scrollInsets.applied.removeAll()
      list.contentInset = .zero
      list.frame = CGRect(x: 0, y: 404, width: 390, height: 100)
      list.contentOffset = .zero
      revealEditedCaret(note, in: body)
      check(list.contentOffset == .zero, "an unrelated port followed the keyboard")
      list.frame.size.height = 104
      revealEditedCaret(note, in: body)
      check(caretVisible(), "an edit stayed below the resized viewport")
      list.contentOffset = .zero
      revealResizedEditor(list, in: body)
      check(caretVisible() && list.contentInset == .zero,
        "a shorter port must reveal the caret without a second inset")
      // An undocked keyboard can move over a stationary caret. Only the
      // enclosing list should move, even without a settled-height listener.
      postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)
      list.frame = panel.bounds
      list.contentOffset = .zero
      list.contentInset = UIEdgeInsets(top: 12, left: 0, bottom: 14, right: 0)
      let savedInsets = list.adjustedContentInset
      func cursor() -> CGRect {
        note.convert(note.caretRect(for: note.selectedTextRange!.end), to: panel)
      }
      func floatKeys(_ rect: CGRect) {
        let screen = phone.screen.coordinateSpace.convert(rect, from: panel)
        postKeyboard(UIResponder.keyboardWillChangeFrameNotification, screenRect: screen)
        postKeyboard(UIResponder.keyboardDidChangeFrameNotification, screenRect: screen)
      }
      let initialCursor = cursor()
      let keys = CGRect(x: initialCursor.minX - 20, y: initialCursor.minY - 8, width: 200, height: 112)
      let count = body.resizeCount
      floatKeys(keys.offsetBy(dx: 90, dy: 0))
      check(cursor() == initialCursor, "a keyboard beside the insertion point moved the list")
      floatKeys(keys)
      check(abs(cursor().maxY - keys.minY) < 1 && caretVisible(),
        "a floating keyboard covered the insertion point")
      check(body.resizeCount == count && list.adjustedContentInset == savedInsets
        && FoldHost.sampleKeyboardHeight(of: body) == 0,
        "a floating rectangle changed the viewport or the safe area")
      list.contentOffset = .zero
      floatKeys(keys)
      check(list.contentOffset == .zero, "duplicate floating frame reclaimed a manual scroll")
      revealEditedCaret(note, in: body)
      check(cursor().intersection(keys).isEmpty && caretVisible(), "an edit stayed under floating keys")
      list.contentOffset.y = 160
      let below = CGRect(x: cursor().minX - 20, y: cursor().maxY - 104, width: 200, height: 112)
      list.simulatedDrag = true
      floatKeys(below)
      check(list.contentOffset.y == 160, "a floating keyboard interrupted a drag")
      list.simulatedDrag = false
      KeyboardHost.revealFloating(note, in: body)
      check(abs(cursor().minY - below.maxY) < 1, "the closer opening below the keys was ignored")
      // A horizontal port can expose the caret to the left without moving vertically.
      list.contentSize = CGSize(width: 900, height: list.bounds.height - 26)
      list.contentOffset = CGPoint(x: 0, y: -12)
      let side = CGRect(x: cursor().minX - 4, y: cursor().minY - 38, width: 148, height: 120)
      body.views[9] = nil
      floatKeys(side.offsetBy(dx: -2, dy: 0))
      check(list.contentOffset.x == 0, "a retired editor moved the strip")
      body.views[9] = note
      floatKeys(side)
      check(abs(cursor().maxX - side.minX) < 1 && list.contentOffset.y == -12,
        "the horizontal port failed to reveal its caret beside floating keys")
      phone.isHidden = true
      phone.rootViewController = nil
    #endif

    // 9. Releasing a ScreenController deallocates both controller and associated KeyboardHost
    //    without retain cycles and removes keyboard observers cleanly.
    weak var weakController: ScreenController?
    autoreleasepool {
      let ephemeral = ScreenController()
      weakController = ephemeral
      let ephemeralRoot = FakeRootView(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
      ephemeral.view = ephemeralRoot
      ephemeralRoot.setNeedsLayout()
      ephemeralRoot.layoutIfNeeded()
    }
    check(weakController == nil, "KeyboardHost must not create a retain cycle with ScreenController")
    postKeyboard(
      UIResponder.keyboardWillChangeFrameNotification,
      screenRect: CGRect(x: 0, y: 508, width: 390, height: 336)
    )
    postKeyboard(UIResponder.keyboardWillHideNotification, screenRect: nil)

    window.isHidden = true
    window.rootViewController = nil
    print("IOS_KEYBOARD_RESIZE_PASSED")
    exit(0)
  }
}
"#;

#[test]
#[ignore = "runs production and seeded hosts on a dedicated iOS simulator"]
fn ios_keyboard_notifications_resize_viewport_and_update_fold_host() {
    let sdk = sim_sdk();
    let fold_sdk = exact_apple_tool::build::fold_sdk_source(&sdk).unwrap();
    let triple = sim_target();
    let swift_dir = repo_root().join("apple/swift");
    let app_src = fs::read_to_string(swift_dir.join("App.swift"))
        .unwrap()
        .replacen(
            "@main\nfinal class AppDelegate",
            "final class AppDelegate",
            1,
        );
    let kb_src = fs::read_to_string(swift_dir.join("KeyboardHost.swift")).unwrap();
    let field_src = fs::read_to_string(swift_dir.join("FieldCommands.swift")).unwrap();
    let focus = fs::read_to_string(swift_dir.join("FieldFocus.swift")).unwrap();
    let autofocus = fs::read_to_string(swift_dir.join("FieldAutofocus.swift")).unwrap();
    let search = include_str!("../../swift/HeaderSearch.swift");
    let start = search
        .find("@MainActor\nfunc floatingSearchEditor(")
        .unwrap();
    let end = search.find("@MainActor\nfunc applySearchGate(").unwrap();
    let owners = &search[start..end];
    let (rotation, _) = include_str!("../../swift/Viewport.swift")
        .split_once("#if SCROLL && VIEWPORT")
        .unwrap();
    let kb_src = format!("{rotation}\n{kb_src}\n{field_src}\n{focus}\n{autofocus}\n{owners}");
    let fold_src = fs::read_to_string(swift_dir.join("FoldHost.swift")).unwrap();

    let compile_full = |dir: &Path, kb: &str, name: &str| -> PathBuf {
        let app_path = dir.join("App.swift");
        let kb_path = dir.join("KeyboardHost.swift");
        let fold_path = dir.join("FoldHost.swift");
        let links_path = dir.join("Links.swift");
        let harness_path = dir.join("Harness.swift");
        let bin_path = dir.join(name);
        fs::write(&app_path, &app_src).unwrap();
        fs::write(&kb_path, kb).unwrap();
        fs::write(&fold_path, &fold_src).unwrap();
        fs::write(&links_path, KEYBOARD_LINKS_SWIFT).unwrap();
        fs::write(&harness_path, KEYBOARD_RESIZE_HARNESS_SWIFT).unwrap();
        let out = Command::new("xcrun")
            .args([
                "swiftc",
                "-parse-as-library",
                "-sdk",
                &sdk,
                "-target",
                &triple,
                "-swift-version",
                "5",
                "-D",
                "VIEWPORT",
                "-D",
                "FIELD",
                "-D",
                "SCROLL",
                "-D",
                "REFERENCE",
                app_path.to_str().unwrap(),
                kb_path.to_str().unwrap(),
                fold_path.to_str().unwrap(),
                fold_sdk.to_str().unwrap(),
                links_path.to_str().unwrap(),
                harness_path.to_str().unwrap(),
                "-o",
                bin_path.to_str().unwrap(),
            ])
            .output()
            .expect("compile ios keyboard resize harness");
        assert!(
            out.status.success(),
            "swiftc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        bin_path
    };

    let tmp = tempfile::tempdir().unwrap();

    // P9: App.swift without KeyboardHost.swift (minimal hello/reference configuration) must
    // compile cleanly and emit zero KeyboardHost symbols.
    let no_kb_harness = KEYBOARD_RESIZE_HARNESS_SWIFT.replace(
        "controller.fitViewport(session, cover: false)",
        "session.viewportCover = false",
    );
    let no_kb_app = tmp.path().join("AppNoKb.swift");
    let no_kb_fold = tmp.path().join("FoldNoKb.swift");
    let no_kb_harness_path = tmp.path().join("HarnessNoKb.swift");
    let no_kb_bin = tmp.path().join("ios_keyboard_no_kb");
    fs::write(&no_kb_app, &app_src).unwrap();
    fs::write(&no_kb_fold, &fold_src).unwrap();
    fs::write(&no_kb_harness_path, &no_kb_harness).unwrap();
    let no_kb_out = Command::new("xcrun")
        .args([
            "swiftc",
            "-parse-as-library",
            "-Osize",
            "-whole-module-optimization",
            "-sdk",
            &sdk,
            "-target",
            &triple,
            "-swift-version",
            "5",
            "-D",
            "REFERENCE",
            no_kb_app.to_str().unwrap(),
            no_kb_fold.to_str().unwrap(),
            fold_sdk.to_str().unwrap(),
            no_kb_harness_path.to_str().unwrap(),
            "-o",
            no_kb_bin.to_str().unwrap(),
        ])
        .output()
        .expect("compile non-KeyboardHost App.swift harness");
    assert!(
        no_kb_out.status.success(),
        "swiftc without KeyboardHost.swift failed:\n{}",
        String::from_utf8_lossy(&no_kb_out.stderr)
    );
    let nm_out = Command::new("xcrun")
        .args(["nm", no_kb_bin.to_str().unwrap()])
        .output()
        .expect("nm on non-KeyboardHost binary");
    assert!(nm_out.status.success());
    let nm_text = String::from_utf8_lossy(&nm_out.stdout);
    assert!(
        !nm_text.contains("KeyboardHost"),
        "P9: binary compiled without KeyboardHost.swift must contain zero KeyboardHost symbols"
    );

    let bin = compile_full(tmp.path(), &kb_src, "ios_keyboard_resize");

    let clipped = kb_src.replace(
        "scroll.scrollRectToVisible(target, animated: false)",
        "scroll.scrollRectToVisible(caret, animated: false)",
    );
    assert_ne!(clipped, kb_src);
    let clipped_bin = compile_full(tmp.path(), &clipped, "keyboard_clipped_editor");
    let covered = kb_src.replace(
        "scroll.scrollRectToVisible(target, animated: false)",
        "_ = target",
    );
    assert_ne!(covered, kb_src);
    let covered_bin = compile_full(tmp.path(), &covered, "keyboard_covered_caret");
    let stationary = kb_src.replace("Self.revealFloating(input, in: session)", "_ = session");
    assert_ne!(stationary, kb_src);
    let stationary_bin = compile_full(tmp.path(), &stationary, "floating_over_caret");
    let vertical = kb_src.replace(
        "guard abs(step) < best",
        "guard !horizontal, abs(step) < best",
    );
    assert_ne!(vertical, kb_src);
    let vertical_bin = compile_full(tmp.path(), &vertical, "floating_vertical_only");
    let repeated = kb_src.replace("if moved, minY == nil", "if minY == nil");
    assert_ne!(repeated, kb_src);
    let repeated_bin = compile_full(tmp.path(), &repeated, "floating_repeated");
    let idle = kb_src.replace("KeyboardHost.reveal(area, in: scroll)", "return");
    assert_ne!(idle, kb_src);
    let idle_bin = compile_full(tmp.path(), &idle, "keyboard_idle_edit");
    let resized = kb_src.replace("guard endsAtKeyboard(scroll),", "guard false,");
    assert_ne!(resized, kb_src);
    let resized_bin = compile_full(tmp.path(), &resized, "keyboard_resized_port");
    let duplicate_layout = kb_src.replace("previous != clearance", "true");
    assert_ne!(duplicate_layout, kb_src);
    let duplicate_layout_bin =
        compile_full(tmp.path(), &duplicate_layout, "keyboard_duplicate_layout");

    // W1 negative control 1: dropping keyboard notification observer registration MUST fail.
    let no_observers_src = kb_src.replacen(
        "center.addObserver(\n      self, selector: selector, name: UIResponder.keyboardWillChangeFrameNotification, object: nil)",
        "let _ = (center, selector)",
        1,
    );
    assert_ne!(
        no_observers_src, kb_src,
        "W1 observer registration anchor must exist in KeyboardHost.swift"
    );
    let no_observers_bin = compile_full(tmp.path(), &no_observers_src, "ios_keyboard_no_observers");

    // W1 negative control 2: comparing against pre-notification openKeyboardMinY instead of
    // laidOutMinY MUST fail the first-open keyboardLayoutGuide race.
    let race_seed_src = kb_src.replacen(
        "    observedFrame = rect",
        "    let prev = controller?.viewIfLoaded.flatMap { openKeyboardMinY(in: $0) }\n    observedFrame = rect",
        1,
    ).replacen("minY != laidOutMinY", "minY != prev", 1);
    assert_ne!(
        race_seed_src, kb_src,
        "W1 laidOutMinY race anchor must exist in KeyboardHost.swift"
    );
    let race_seed_bin = compile_full(tmp.path(), &race_seed_src, "ios_keyboard_race_seed");

    // W1 negative control 3: clearing observedFrame to nil on hide falls back to stale
    // keyboardLayoutGuide and MUST fail.
    let stale_hide_src = kb_src.replacen(
        "      rect = .zero",
        "      observedFrame = nil\n      if let controller, controller.isViewLoaded {\n        controller.view.setNeedsLayout()\n        if controller.view.window != nil { controller.view.layoutIfNeeded() }\n      }\n      return",
        1,
    );
    assert_ne!(
        stale_hide_src, kb_src,
        "W1 keyboard hide anchor must exist in KeyboardHost.swift"
    );
    let stale_hide_bin = compile_full(tmp.path(), &stale_hide_src, "ios_keyboard_stale_hide");

    let partial = kb_src.replacen(
        "      local.minX <= safe.minX + 1, local.maxX >= safe.maxX - 1,",
        "",
        1,
    );
    assert_ne!(partial, kb_src);
    let partial_bin = compile_full(tmp.path(), &partial, "keyboard_partial_width");

    let missed_zero = kb_src.replacen(
        "minY == nil || selectEditor",
        "rect.isEmpty || selectEditor",
        1,
    );
    assert_ne!(missed_zero, kb_src);
    let missed_zero_bin = compile_full(tmp.path(), &missed_zero, "keyboard_missed_zero");

    let stale_end = kb_src.replacen("guard let end, end == observedFrame", "guard let end", 1);
    assert_ne!(stale_end, kb_src);
    let stale_end_bin = compile_full(tmp.path(), &stale_end, "keyboard_stale_end");

    let no_blur = kb_src.replace("endEditing(false)", "endEditing(true)");
    assert_ne!(no_blur, kb_src);
    let forced_bin = compile_full(tmp.path(), &no_blur, "keyboard_forced_blur");
    let refocus = kb_src.replacen("old?.generation != node.generation", "true", 1);
    assert_ne!(refocus, kb_src);
    let refocus_bin = compile_full(tmp.path(), &refocus, "keyboard_refocus");
    let subtree = kb_src.replacen(
        "return host.views[id] === input",
        "return input.isDescendant(of: view)",
        1,
    );
    assert_ne!(subtree, kb_src);
    let subtree_bin = compile_full(tmp.path(), &subtree, "keyboard_subtree");
    let retired = kb_src.replacen(
        "return host.views[id] === input",
        "return host.views[id] != nil",
        1,
    );
    assert_ne!(retired, kb_src);
    let retired_bin = compile_full(tmp.path(), &retired, "keyboard_retired");
    let local_focus = kb_src.replacen("field.window === window", "field.isDescendant(of: self)", 1);
    assert_ne!(local_focus, kb_src);
    let focus_bin = compile_full(tmp.path(), &local_focus, "keyboard_local_focus");
    let forwarded = kb_src.replacen(
        "let focused = view.isFirstResponder",
        "if view.isFirstResponder { return view }\n    let focused = false",
        1,
    );
    assert_ne!(forwarded, kb_src);
    let forwarded_bin = compile_full(tmp.path(), &forwarded, "keyboard_forwarded");
    let mismatched = kb_src.replacen("field.tag == Int(id), ", "", 1);
    assert_ne!(mismatched, kb_src);
    let tag_bin = compile_full(tmp.path(), &mismatched, "keyboard_tag");
    let inactive = kb_src.replacen(
        "if kind == 3, let window, window.isKeyWindow, !window.isHidden,",
        "if kind == 3, let window,",
        1,
    );
    assert_ne!(inactive, kb_src);
    let inactive_bin = compile_full(tmp.path(), &inactive, "keyboard_inactive");
    let ancestry = kb_src.replacen("if nativeSearchField(input) { return false }", "", 1);
    assert_ne!(ancestry, kb_src);
    let ancestry_bin = compile_full(tmp.path(), &ancestry, "keyboard_search_ancestry");
    let duplicate = kb_src.replacen("view === nav.navigationBar || ", "", 1);
    assert_ne!(duplicate, kb_src);
    let duplicate_bin = compile_full(tmp.path(), &duplicate, "keyboard_duplicate");
    let hidden = kb_src.replacen(" || view.accessibilityElementsHidden", "", 1);
    assert_ne!(hidden, kb_src);
    let hidden_bin = compile_full(tmp.path(), &hidden, "keyboard_hidden");
    let steal = kb_src.replace(
        "host.textInputPermitsEdit(field), KeyboardHost.firstResponder(in: window) == nil,",
        "host.textInputPermitsEdit(field),",
    );
    assert_ne!(steal, kb_src);
    let steal_bin = compile_full(tmp.path(), &steal, "keyboard_steal");
    let missed = kb_src.replace(
        "func preserveSidebarEdit(_ primary: UINavigationController) {",
        "func preserveSidebarEdit(_ primary: UINavigationController) { return",
    );
    assert_ne!(missed, kb_src);
    let missed_bin = compile_full(tmp.path(), &missed, "keyboard_missing_resume");
    let selection = kb_src.replace(
        "field.selectedTextRange = range",
        "field.selectedTextRange = nil",
    );
    assert_ne!(selection, kb_src);
    let selection_bin = compile_full(tmp.path(), &selection, "keyboard_selection");
    let sim = Simulator::fresh_named("keyboard-resize").expect("owned simulator");
    let res = sim.run_probe(&bin).expect("run keyboard probe");
    let stdout = String::from_utf8_lossy(&res.stdout);
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        res.status.success() && stdout.contains("IOS_KEYBOARD_RESIZE_PASSED"),
        "ios keyboard resize test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    for (binary, failure) in [
        (
            &stationary_bin,
            "a floating keyboard covered the insertion point",
        ),
        (
            &vertical_bin,
            "the horizontal port failed to reveal its caret",
        ),
        (
            &repeated_bin,
            "duplicate floating frame reclaimed a manual scroll",
        ),
        (
            &resized_bin,
            "a shorter port must reveal the caret without a second inset",
        ),
        (
            &idle_bin,
            "typing below the keyboard left the last line covered",
        ),
        (&clipped_bin, "a short editor must fit above the keyboard"),
        (
            &covered_bin,
            "docked keyboard left the insertion point covered",
        ),
        (
            &duplicate_layout_bin,
            "unchanged keyboard reclaimed a manual scroll",
        ),
        (&selection_bin, "replacement field lost the selection"),
        (&steal_bin, "sidebar took focus from another editor"),
        (&missed_bin, "moving the sidebar ended an active edit"),
        (&missed_zero_bin, "undocking must clear settled height"),
        (&hidden_bin, "covered editor remained accessible"),
        (&duplicate_bin, "navigation bar published the editor twice"),
        (
            &ancestry_bin,
            "retired search cannot regain ownership by ancestry",
        ),
        (
            &forwarded_bin,
            "a forwarding container must yield its editor",
        ),
        (
            &tag_bin,
            "a different node tag cannot receive field commands",
        ),
        (
            &inactive_bin,
            "an inactive window cannot dismiss a presented editor",
        ),
        (&subtree_bin, "presented editor must own the settled height"),
        (
            &retired_bin,
            "a replaced editor cannot confirm a pending height",
        ),
        (
            &focus_bin,
            "presented editor must receive focus and local dismissal",
        ),
        (
            &refocus_bin,
            "retained and unmarked fields cannot recapture focus",
        ),
        (&forced_bin, "command-only order and local dismissal"),
        (&stale_end_bin, "stale completion must be ignored"),
        (
            &partial_bin,
            "partial-width keyboard must leave the viewport and fold sample unchanged",
        ),
        (
            &no_observers_bin,
            "first-open keyboardWillChangeFrameNotification must shrink",
        ),
        (
            &race_seed_bin,
            "first-open keyboardWillChangeFrameNotification must shrink",
        ),
        (&stale_hide_bin, "keyboardWillHideNotification must restore"),
    ] {
        let result = sim.run_probe(binary).expect("run keyboard mutation");
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(failure),
            "{}: expected {failure}, got {}: {error}",
            binary.display(),
            result.status
        );
    }
}
