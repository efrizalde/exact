#if os(iOS)
  import UIKit
#else
  import AppKit
#endif

struct SceneFlag {
  static let disabled: UInt32 = 1
}

final class Snapshot {
  var flags: UInt32 = 0
  var inert = false
  func node(_ id: UInt32) -> Snapshot? { id == 1 || id == 2 ? self : nil }
  func fieldInert(_ id: UInt32) -> Bool { inert }
}

#if os(iOS)
  @MainActor protocol TextInputView: UIView, UITextInput {
    var textInputHost: SessionView? { get }
    var textInputIsEnabled: Bool { get }
  }
  extension UITextField: TextInputView {
    var textInputHost: SessionView? { superview as? SessionView }
    var textInputIsEnabled: Bool { isEnabled }
  }
  extension UITextView: TextInputView {
    var textInputHost: SessionView? { superview as? SessionView }
    var textInputIsEnabled: Bool { isEditable }
  }

  final class SessionView: UIView {
    let session: UnsafeMutableRawPointer? = .allocate(byteCount: 1, alignment: 1)
    let snapshot: Snapshot? = Snapshot()
    var views: [UInt32: UIView] = [:]
    deinit { session?.deallocate() }

    func send(_ words: [(UInt32, UInt32)]) {
      applyFieldCommands(session!, ExactSceneAcknowledgement(words: words))
    }
  }

  enum KeyboardHost {
    static func firstResponder(in window: UIWindow) -> UIView? { nil }
    static func owns(_ view: UIView, in host: SessionView) -> Bool { false }
  }

  typealias Receive = @convention(c) (UnsafeMutableRawPointer?, UInt32, UInt32) -> Void
  struct ExactSceneAcknowledgement {
    var words: [(UInt32, UInt32)]
  }
  func takeFieldCommands(_: UnsafeMutableRawPointer, _: UnsafeMutableRawPointer, _: Receive)
    -> UInt32
  {
    fatalError("an acknowledgement is required")
  }
  func acknowledgeFieldCommands(
    _: UnsafeMutableRawPointer, _ ack: inout ExactSceneAcknowledgement,
    _ buffer: UnsafeMutableRawPointer, _ receive: Receive
  ) -> UInt32 {
    for (kind, arg) in ack.words { receive(buffer, kind, arg) }
    return UInt32(ack.words.count)
  }
#else
  final class SessionView: NSView {
    let retired = false
    let snapshot: Snapshot? = Snapshot()
    var views: [UInt32: NSView] = [:]
    func acceptsMacEditor(_ node: Snapshot, _ scene: Snapshot) -> Bool {
      node.flags == 0 && !scene.inert
    }
    func send(_ words: [(UInt32, UInt32)]) {
      for i in words.indices where words[i].0 == 68 { applyEditorRange(words, at: i) }
    }
  }
  @MainActor func appSearchField(_ host: SessionView, _ id: UInt32) -> NSTextField? { nil }
  @MainActor func macFieldNodeId(_ view: NSView) -> UInt32? {
    (view.superview as? SessionView)?.views.first { $0.value === view }?.key
  }
  @MainActor func macInputWindow(_ host: SessionView) -> NSWindow? { host.window }
#endif

@main
enum EditorTest {
  @MainActor static func main() {
    let host = SessionView(frame: CGRect(x: 0, y: 0, width: 320, height: 240))
    #if os(iOS)
      let window = UIWindow(frame: host.bounds)
      window.addSubview(host)
      window.makeKeyAndVisible()
    #else
      _ = NSApplication.shared
      let window = NSWindow(
        contentRect: host.bounds, styleMask: .titled, backing: .buffered, defer: false)
      window.contentView = host
      window.makeKeyAndOrderFront(nil)
    #endif
    for id: UInt32 in [1, 2] {
      let sample = id == 1 ? "a🍎b" : "a🍎\nb"
      #if os(iOS)
        let editor: any TextInputView
        if id == 1 {
          let field = UITextField(frame: host.bounds)
          field.text = sample
          editor = field
        } else {
          let area = UITextView(frame: host.bounds)
          area.text = sample
          editor = area
        }
        editor.tag = Int(id)
        host.views[id] = editor
        host.addSubview(editor)
        host.send([(2, id), (66, id), (67, 1), (68, 3)])
        func current() -> NSRange {
          guard editor.isFirstResponder, let range = editor.selectedTextRange else {
            fatalError("focus lost")
          }
          return NSRange(
            location: editor.offset(from: editor.beginningOfDocument, to: range.start),
            length: editor.offset(from: range.start, to: range.end))
        }
      #else
        let view: NSView
        if id == 1 {
          view = NSTextField(string: sample)
        } else {
          let area = NSTextView(frame: host.bounds)
          area.string = sample
          view = area
        }
        view.frame = host.bounds
        host.views[id] = view
        host.addSubview(view)
        precondition(window.makeFirstResponder(view))
        let editor = window.firstResponder as! NSTextView
        host.send([(66, id), (67, 1), (68, 3)])
        func current() -> NSRange {
          precondition(editor === window.firstResponder)
          return editor.selectedRange()
        }
      #endif

      func select(_ a: UInt32, _ b: UInt32) { host.send([(66, id), (67, a), (68, b)]) }
      precondition(current() == NSRange(location: 1, length: 2), "UTF16 selection")
      select(3, .max)
      precondition(current() == NSRange(location: 3, length: sample.utf16.count - 3))
      select(.max, 1)
      let caret = NSRange(location: 1, length: 0)
      precondition(current() == caret, "reversed range")
      host.send([(66, id), (67, 0)])
      host.send([(68, 3)])
      host.send([(66, id), (67, 0), (66, id), (68, 3)])
      host.send([(66, id), (67, 0), (61, 0), (68, 3)])
      host.send([(66, 3 - id), (67, 0), (68, 3)])
      precondition(current() == caret, "partial or unfocused selection")
      host.snapshot?.inert = true
      select(0, 3)
      host.snapshot?.inert = false
      host.snapshot?.flags = SceneFlag.disabled
      select(0, 3)
      host.snapshot?.flags = 0
      precondition(current() == caret, "ineligible selection")
      #if os(iOS)
        let all = editor.textRange(from: editor.beginningOfDocument, to: editor.endOfDocument)!
        precondition(editor.text(in: all) == sample)
        editor.setMarkedText("仮", selectedRange: NSRange(location: 1, length: 0))
        precondition(editor.markedTextRange != nil)
      #else
        precondition(editor.string == sample)
        editor.setMarkedText(
          "仮", selectedRange: NSRange(location: 1, length: 0),
          replacementRange: NSRange(location: NSNotFound, length: 0))
        precondition(editor.hasMarkedText())
      #endif
      let composing = current()
      select(0, 0)
      precondition(composing == current(), "composition changed")
      editor.unmarkText()
      print("EDITOR_RANGE_PASSED", id)
    }
    #if os(macOS)
      checkInlineSelection(host)
    #endif
    withExtendedLifetime(window) {}
  }
}
