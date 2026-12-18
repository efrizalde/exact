import UIKit

@inline(__always) private func layoutTextMaterial<T: UIView>(_: T) {}
@inline(__always) private func revealEditedCaret<T: UIView>(_: T, in _: SessionView) {}

/// Multiline input shares controlled values and composition with UITextField (LLP 1245.000 S2).
@MainActor
class SceneTextArea: UITextView, TextInputView {
  let placeholderLabel = UILabel()
  private var editingActive = false
  fileprivate var sceneTraits: UIAccessibilityTraits = []

  // Even an empty assignment to UIKit suppresses the live keyboard focus trait.
  override var accessibilityTraits: UIAccessibilityTraits {
    get { super.accessibilityTraits.union(sceneTraits) }
    set { super.accessibilityTraits = newValue }
  }

  override init(frame: CGRect, textContainer: NSTextContainer?) {
    super.init(frame: frame, textContainer: textContainer)
    backgroundColor = .clear
    textContainerInset = .zero
    self.textContainer.lineFragmentPadding = 0
    (isScrollEnabled, alwaysBounceVertical) = (true, false)
    (placeholderLabel.numberOfLines, placeholderLabel.textColor) = (0, .placeholderText)
    (placeholderLabel.isUserInteractionEnabled, placeholderLabel.isAccessibilityElement) = (
      false, false
    )
    addSubview(placeholderLabel)
  }

  required init?(coder: NSCoder) {
    preconditionFailure("create a SceneTextArea from scene revision state")
  }

  override var text: String! { didSet { syncPlaceholderVisibility() } }
  override var font: UIFont? {
    didSet {
      placeholderLabel.font = font
      setNeedsLayout()
    }
  }
  override var textAlignment: NSTextAlignment {
    didSet { placeholderLabel.textAlignment = textAlignment }
  }
  override var semanticContentAttribute: UISemanticContentAttribute {
    didSet { placeholderLabel.semanticContentAttribute = semanticContentAttribute }
  }
  override var textContainerInset: UIEdgeInsets { didSet { setNeedsLayout() } }

  override func layoutSubviews() {
    super.layoutSubviews()
    layoutTextMaterial(self as UITextView)
    let inset = textContainerInset
    let availW = max(0, bounds.width - inset.left - inset.right)
    let size = placeholderLabel.sizeThatFits(
      CGSize(width: availW, height: .greatestFiniteMagnitude))
    placeholderLabel.frame = CGRect(
      x: inset.left, y: inset.top, width: availW,
      height: min(size.height, max(0, bounds.height - inset.top - inset.bottom)))
  }

  func syncPlaceholderVisibility() {
    placeholderLabel.isHidden = hasText || (placeholderLabel.text?.isEmpty ?? true)
  }
  func setEditingActive(_ active: Bool) { editingActive = active }

  var textInputText: String {
    get { text ?? "" }
    set { text = newValue }
  }
  var textInputIsEditing: Bool { editingActive || isFirstResponder }
  var textInputIsEnabled: Bool { isUserInteractionEnabled && isEditable }
  var textInputHost: SessionView? { delegate as? SessionView }
  var textInputIsSecure: Bool { isSecureTextEntry }
  func textInputResetRecycled() {
    editingActive = false
    sceneTraits = []
    isEditable = true
    isUserInteractionEnabled = true
    contentOffset = .zero
    textInputSetPlaceholder("", colour: nil)
  }
  func textInputApplyStyle(
    font: UIFont, adjustsFont: Bool, color: UIColor, alignment: NSTextAlignment?
  ) {
    let insets = textInputHost?.fieldContentInsets(UInt32(clamping: tag)) ?? .zero
    if textContainerInset != insets { textContainerInset = insets }
    adjustsFontForContentSizeCategory = adjustsFont
    if self.font != font { self.font = font }
    if textColor != color { textColor = color }
    if let alignment, textAlignment != alignment { textAlignment = alignment }
  }

  func textInputSetPlaceholder(_ value: String, colour: UIColor?) {
    placeholderLabel.text = value
    placeholderLabel.textColor = colour ?? .placeholderText
    placeholderLabel.font = font
    syncPlaceholderVisibility()
    setNeedsLayout()
  }

  func textInputApplyTraits(
    _ cap: UITextAutocapitalizationType, _ inputView: UIView?, _ kb: UIKeyboardType,
    _ ret: UIReturnKeyType, _ content: UITextContentType?, _ corr: UITextAutocorrectionType,
    _ spell: UITextSpellCheckingType, _ secure: Bool
  ) -> Bool {
    let changed =
      isFirstResponder
      && (textContentType != content || isSecureTextEntry != secure || keyboardType != kb
        || returnKeyType != ret || autocapitalizationType != cap || autocorrectionType != corr
        || spellCheckingType != spell)
    (autocapitalizationType, self.inputView, keyboardType, returnKeyType, textContentType) = (
      cap, inputView, kb, ret, content
    )
    (autocorrectionType, spellCheckingType, isSecureTextEntry) = (corr, spell, secure)
    return changed
  }

  func textInputApplyEnabled(_ enabled: Bool, editable: Bool, readonly: Bool) {
    let interactive = enabled && (editable || isScrollEnabled)
    if isUserInteractionEnabled != interactive { isUserInteractionEnabled = interactive }
    let canEdit = enabled && editable && !readonly
    if isEditable != canEdit { isEditable = canEdit }
  }
  func textInputRetireDelegate() { delegate = nil }
}

@inline(__always) private func reportTextAreaSelection<T: UITextView>(_: T) {}

extension SessionView: UITextViewDelegate {
  func installTextArea(_ area: SceneTextArea) { area.delegate = self }
  func textView(
    _ textView: UITextView, shouldChangeTextIn _: NSRange, replacementText _: String
  ) -> Bool {
    guard let area = textView as? SceneTextArea else { return false }
    return textInputPermitsEdit(area, continuingComposition: true)
  }
  func textViewDidBeginEditing(_ textView: UITextView) {
    guard let area = textView as? SceneTextArea else { return }
    area.setEditingActive(true)
    textInputDidBegin(area)
  }
  func textViewDidChange(_ textView: UITextView) {
    guard let area = textView as? SceneTextArea else { return }
    area.syncPlaceholderVisibility()
    revealEditedCaret(area as UITextView, in: self)
    if listensToFieldEdits() { textInputDidEdit(area) }
  }
  func textViewDidChangeSelection(_ textView: UITextView) {
    guard let area = textView as? SceneTextArea else { return }
    textInputDidChangeSelection(area)
    reportTextAreaSelection(area)
  }
  func textViewDidEndEditing(_ textView: UITextView) {
    guard let area = textView as? SceneTextArea else { return }
    area.setEditingActive(false)
    textInputDidEnd(area)
  }
}

@MainActor
func setSceneTraits(_: SessionView, _ view: UIView, _ traits: UIAccessibilityTraits) {
  if let area = view as? SceneTextArea {
    area.sceneTraits = traits
  } else {
    view.accessibilityTraits = traits
  }
}
