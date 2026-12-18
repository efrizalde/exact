import ObjectiveC
import UIKit

/// Opt-in controller-owned software keyboard observer (`P9`, `P11`, `P12`).
///
/// Linked only into plans that mount text fields, read keyboard height, or host native views.
/// Attached to `ScreenController` via associated object so apps without keyboard resizing
/// link zero observer code and carry zero stored properties.
@MainActor
final class KeyboardHost: NSObject {
  private weak var controller: ScreenController?
  private let onRest: ((SessionView) -> Void)?
  private weak var pendingWindow: UIWindow?
  private var generation: UInt = 0
  private weak var owner: SessionView?
  private weak var editor: UIView?
  private var observedFrame: CGRect?
  private var laidOutMinY: CGFloat?

  @inline(__always)
  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(KeyboardHost.self as AnyObject).toOpaque())
  }

  private static func attached(to controller: ScreenController) -> KeyboardHost? {
    objc_getAssociatedObject(controller, assocKey()) as? KeyboardHost
  }

  static func ensure(on controller: ScreenController, onRest: ((SessionView) -> Void)? = nil) {
    guard attached(to: controller) == nil else { return }
    let host = KeyboardHost(controller: controller, onRest: onRest)
    objc_setAssociatedObject(controller, assocKey(), host, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  static func recordLayout(on controller: ScreenController, base: CGRect, minY: CGFloat?) {
    if base.width > 0 && base.height > 0 {
      attached(to: controller)?.laidOutMinY = minY
    }
  }

  #if FIELD && SCROLL
    static func revealCaret(
      in scroll: UIScrollView, owner: SessionView, previous: CGFloat?, clearance: CGFloat
    ) {
      guard previous != clearance else { return }
      revealCaret(in: scroll, owner: owner)
    }

    fileprivate static func revealCaret(in scroll: UIScrollView, owner: SessionView) {
      guard let window = scroll.window, window.isKeyWindow,
        !window.isHidden, let screen = window.rootViewController as? ScreenController,
        let input = attached(to: screen)?.activeEditor(in: window) as? (UIView & UITextInput),
        input.isDescendant(of: scroll), owns(input, in: owner), !nativeSearchField(input)
      else { return }
      reveal(input, in: scroll)
    }

    fileprivate static func reveal(_ input: UIView & UITextInput, in scroll: UIScrollView) {
      guard scroll.isScrollEnabled, !scroll.isTracking, !scroll.isDragging, !scroll.isDecelerating,
        let end = input.selectedTextRange?.end
      else { return }
      let visible = scroll.bounds.inset(by: scroll.adjustedContentInset)
      let caret = input.convert(input.caretRect(for: end), to: scroll)
      guard !visible.isEmpty, !caret.isEmpty, !visible.contains(caret) else { return }
      // Show as much of the editor as fits around the live insertion point.
      // Leave horizontal placement to the caret, even for a wide text view.
      let field = input.convert(input.bounds, to: scroll)
      let height = min(visible.height, field.height)
      let top = min(max(field.minY, caret.midY - height / 2), field.maxY - height)
      let target = CGRect(x: caret.minX, y: top, width: caret.width, height: height)
      scroll.scrollRectToVisible(target, animated: false)
    }
  #endif

  private init(controller: ScreenController, onRest: ((SessionView) -> Void)?) {
    self.onRest = onRest
    self.controller = controller
    super.init()
    let center = NotificationCenter.default
    let selector = #selector(handleKeyboard(_:))
    center.addObserver(
      self, selector: selector, name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
    center.addObserver(
      self, selector: selector, name: UIResponder.keyboardWillShowNotification, object: nil)
    center.addObserver(
      self, selector: selector, name: UIResponder.keyboardWillHideNotification, object: nil)
    if onRest != nil {
      for name in [
        UITextField.textDidBeginEditingNotification, UITextView.textDidBeginEditingNotification,
      ] {
        center.addObserver(self, selector: #selector(editingBegan(_:)), name: name, object: nil)
      }
      for name in [UIWindow.didResignKeyNotification, UIWindow.didBecomeHiddenNotification] {
        center.addObserver(self, selector: #selector(expire(_:)), name: name, object: nil)
      }
      for name in [
        UIResponder.keyboardDidChangeFrameNotification,
        UIResponder.keyboardDidShowNotification, UIResponder.keyboardDidHideNotification,
      ] {
        center.addObserver(self, selector: #selector(settled(_:)), name: name, object: nil)
      }
    }
  }

  deinit {
    NotificationCenter.default.removeObserver(self)
  }

  @objc private func handleKeyboard(_ notification: NSNotification) {
    if let window = controller?.viewIfLoaded?.window, !Self.belongs(notification, to: window) {
      return
    }
    let rect: CGRect
    if notification.name == UIResponder.keyboardWillHideNotification {
      // Explicit `.zero` overrides any lagging `keyboardLayoutGuide.layoutFrame` during dismissal.
      rect = .zero
    } else {
      guard
        let end = (notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?
          .cgRectValue
      else { return }
      rect =
        (end.origin.x + end.origin.y + end.size.width + end.size.height).isFinite ? end : .zero
    }
    if onRest != nil { cancelPending() }
    observedFrame = rect
    guard let controller, let root = controller.viewIfLoaded else { return }
    let minY = openKeyboardMinY(in: root)
    // Undocking ends the inset even if the keyboard still intersects the window.
    // Keep the editing session through that last zero after its field resigns.
    if onRest != nil, let window = root.window, !window.isHidden, window.isKeyWindow,
      minY == nil || selectEditor(in: controller, window: window),
      let owner, owner.window === window, controller.sessions.contains(where: { $0 === owner })
    {
      pendingWindow = window
    }
    guard minY != laidOutMinY else { return }
    root.setNeedsLayout()
    if root.window != nil { root.layoutIfNeeded() }
  }

  // UIKit may mount a search field or a sheet outside the session's subtree.
  // Its delegate and mounted identity still name the session that owns edits.
  static func owns(_ input: UIView, in view: SessionView) -> Bool {
    guard let window = view.window, input.window === window else { return false }
    #if FIELD
      if let host = (input as? any TextInputView)?.textInputHost {
        guard host === view, let id = UInt32(exactly: input.tag) else { return false }
        return host.views[id] === input
      }
      // A replaced search field can still be attached during the transition.
      if nativeSearchField(input) { return false }
    #endif
    return input.isDescendant(of: view)
  }

  private func activeEditor(in window: UIWindow) -> UIView? {
    if let editor, editor.window === window, editor.isFirstResponder { return editor }
    editor = Self.firstResponder(in: window)
    return editor
  }

  private func selectEditor(in controller: ScreenController, window: UIWindow) -> Bool {
    // Retain the recipient of a future dismissal after the editor resigns.
    guard let input = activeEditor(in: window),
      let view = controller.sessions.first(where: { Self.owns(input, in: $0) })
    else { return false }
    owner = view
    return true
  }

  static func firstResponder(in view: UIView) -> UIView? {
    // A container can forward first-responder status to its editor. Stop at
    // the text input itself, before reaching its private editing subviews.
    let focused = view.isFirstResponder
    if focused && (view is UITextField || view is UITextView) { return view }
    for child in view.subviews {
      if let input = firstResponder(in: child) { return input }
    }
    return focused ? view : nil
  }

  private func cancelPending() {
    generation &+= 1
    pendingWindow = nil
  }

  // Focus can move between key windows without a hide or frame change.
  @objc private func editingBegan(_ note: NSNotification) {
    guard let input = note.object as? UIView, let window = input.window,
      window.isKeyWindow, !window.isHidden,
      let controller, let host = controller.viewIfLoaded?.window,
      host.screen === window.screen
    else { return }
    let target = window === host ? controller.sessions.first { Self.owns(input, in: $0) } : nil
    if target !== owner { retireEditor() }
    if let target {
      owner = target
      editor = input
    }
  }

  @objc private func expire(_ note: NSNotification) {
    guard let window = note.object as? UIWindow,
      window === pendingWindow || window === owner?.window
    else { return }
    retireEditor()
  }

  private func retireEditor() {
    cancelPending()
    owner = nil
    editor = nil
  }

  private static func belongs(_ note: NSNotification, to window: UIWindow) -> Bool {
    if let screen = note.object as? UIScreen, screen !== window.screen { return false }
    return note.userInfo?[UIResponder.keyboardIsLocalUserInfoKey] as? Bool != false
  }

  @objc private func settled(_ note: NSNotification) {
    guard let onRest, let controller, let window = pendingWindow, Self.belongs(note, to: window)
    else { return }
    guard controller.viewIfLoaded?.window === window, !window.isHidden, window.isKeyWindow else {
      cancelPending()
      return
    }
    let end =
      note.name == UIResponder.keyboardDidHideNotification
      ? CGRect.zero
      : (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue
    guard let end, end == observedFrame else { return }
    guard let view = owner else { return }
    let current = generation
    // Removing a focused field can synchronously finish hiding its keyboard
    // before the viewport report queued by resize. Deliver after that report.
    DispatchQueue.main.async { [weak self, weak view, weak window] in
      guard let self, self.generation == current, let window, self.pendingWindow === window,
        !window.isHidden, window.isKeyWindow, let view, view.window === window,
        let controller = self.controller, controller.sessions.contains(where: { $0 === view })
      else { return }
      if openKeyboardMinY(in: controller.view) == nil {
        self.retireEditor()
      } else {
        self.cancelPending()
        guard let input = self.activeEditor(in: window), Self.owns(input, in: view) else { return }
      }
      onRest(view)
    }
  }

  static func overlapRect(in host: UIView) -> CGRect? {
    var at: UIResponder? = host.next
    var controller: ScreenController?
    while let responder = at {
      if let found = responder as? ScreenController {
        controller = found
        break
      }
      at = responder.next
    }
    guard let screenRect = controller.flatMap({ attached(to: $0)?.observedFrame }) else {
      return nil
    }
    guard !screenRect.isEmpty else { return .zero }
    let local: CGRect
    if let space = host.window?.screen.coordinateSpace {
      local = host.convert(screenRect, from: space)
    } else {
      local = host.convert(screenRect, from: nil)
    }
    // A floating keyboard may cross the bottom of a smaller window. Only
    // a keyboard spanning its usable width creates a shared bottom inset.
    let safe = host.bounds.inset(by: host.safeAreaInsets)
    guard (local.origin.x + local.origin.y + local.size.width + local.size.height).isFinite,
      local.minX <= safe.minX + 1, local.maxX >= safe.maxX - 1,
      local.maxY >= host.bounds.maxY - 1
    else { return .zero }
    let overlap = host.bounds.intersection(local)
    return overlap.isNull || overlap.isEmpty ? .zero : overlap
  }
}

#if FIELD && SCROLL && VIEWPORT
  // A port that ends at the docked keyboard already paid for it in its frame.
  @MainActor private func endsAtKeyboard(_ scroll: UIScrollView) -> Bool {
    guard let screen = scroll.window?.rootViewController as? ScreenController,
      let root = screen.viewIfLoaded, let top = openKeyboardMinY(in: root)
    else { return false }
    let edge = scroll.convert(scroll.bounds, to: root).maxY
    return abs(edge - top) <= 1 / max(1, scroll.traitCollection.displayScale)
  }

  @MainActor func revealResizedEditor(_ scroll: UIScrollView, in owner: SessionView) {
    guard endsAtKeyboard(scroll), let id = UInt32(exactly: scroll.tag),
      owner.views[id] === scroll, owner.scrollInsets.applied[id]?.keyboard != true
    else { return }
    KeyboardHost.revealCaret(in: scroll, owner: owner)
  }

  // The text view can scroll its caret into its own bounds while the keyboard
  // still covers that part of the enclosing scroll view.
  @MainActor func revealEditedCaret(_ area: UITextView, in owner: SessionView) {
    guard area.isFirstResponder, let window = area.window, window.isKeyWindow, !window.isHidden,
      let id = UInt32(exactly: area.tag), owner.views[id] === area
    else { return }
    var parent = area.superview
    while let view = parent, view !== owner {
      if let scroll = view as? UIScrollView, let id = UInt32(exactly: view.tag),
        owner.views[id] === scroll,
        owner.scrollInsets.applied[id]?.keyboard == true || endsAtKeyboard(scroll)
      {
        KeyboardHost.reveal(area, in: scroll)
      }
      parent = view.superview
    }
  }
#endif
