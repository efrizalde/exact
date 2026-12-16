import UIKit

/// Shared controlled-input surface implemented by `UITextField` and `SceneTextArea` (`UITextView`)
/// so IME composition guards, controlled-value sync, styling, and input/change/blur posting obey
/// one semantics (`LLP 1245.000` S2, `P11`).
@MainActor
protocol TextInputView: UIView, UITextInput {
  var textInputText: String { get set }
  var textInputIsEditing: Bool { get }
  var textInputIsEnabled: Bool { get }
  var textInputHost: SessionView? { get }
  var textInputIsSecure: Bool { get }
  func textInputResetRecycled()
  func textInputApplyStyle(
    font: UIFont, adjustsFont: Bool, color: UIColor, alignment: NSTextAlignment?
  )
  func textInputSetPlaceholder(_ text: String, colour: UIColor?)
  func textInputApplyTraits(
    _ cap: UITextAutocapitalizationType, _ inputView: UIView?, _ kb: UIKeyboardType,
    _ ret: UIReturnKeyType, _ content: UITextContentType?, _ corr: UITextAutocorrectionType,
    _ spell: UITextSpellCheckingType, _ secure: Bool
  ) -> Bool
  func textInputApplyEnabled(_ enabled: Bool, editable: Bool, readonly: Bool)
  func textInputRetireDelegate()
}
extension Snapshot {
  // A native editor can cross its own header cover. The scene still checks
  // modal ownership, other covers and authored inert ancestors.
  func fieldInert(_ id: UInt32) -> Bool {
    guard inert(id) else { return false }
    guard let n = node(id) else { return true }
    return !acceptsTarget(id, generation: n.generation)
  }
}
extension UITextField: TextInputView {
  var textInputText: String {
    get { text ?? "" }
    set { text = newValue }
  }
  var textInputIsEditing: Bool { isEditing }
  var textInputIsEnabled: Bool { isEnabled }
  var textInputHost: SessionView? { delegate as? SessionView ?? searchFieldOwner(self) }
  var textInputIsSecure: Bool { isSecureTextEntry }
  func textInputResetRecycled() {}
  func textInputApplyStyle(
    font: UIFont, adjustsFont: Bool, color: UIColor, alignment: NSTextAlignment?
  ) {
    (adjustsFontForContentSizeCategory, self.font, textColor) = (adjustsFont, font, color)
    if let alignment { textAlignment = alignment }
  }
  func textInputSetPlaceholder(_ value: String, colour: UIColor?) {
    (attributedPlaceholder, placeholder) = (nil, value)
    if let colour {
      attributedPlaceholder = NSAttributedString(
        string: value, attributes: [.foregroundColor: colour])
    }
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
  func textInputApplyEnabled(_ enabled: Bool, editable: Bool, readonly _: Bool) {
    let fieldOn = enabled && editable
    if isUserInteractionEnabled != fieldOn { isUserInteractionEnabled = fieldOn }
  }
  func textInputRetireDelegate() { delegate = nil }
}

#if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
  struct FieldChangeDraft {
    let original: String?
    let owner: ShownTarget?
    var capture = FieldCapture()
    var heldCapture: FieldCapture? { owner == nil ? nil : capture }
  }
#endif
enum FieldCompletionBoundary {
  case begin
  case edit(FieldCapture)
  case end, selection, cancel, maySettleInput, returnKey
  case assignment
}
extension SessionView {
  @discardableResult @inline(__always)
  func fieldCompletion<T>(_ field: T, _ boundary: FieldCompletionBoundary) -> Bool { false }
  @inline(__always)
  func cancelFieldCompletion<T>(_ id: T) -> Bool { false }
  @inline(__always)
  func fieldCompletionInputsDrained<T>(_ remaining: T) {}
  @inline(__always)
  func fieldCompletionInputSettled<T>(_ id: T) {}
  @inline(__always) func textInputReadsValue<T>(_ flags: T) -> Bool { true }
  @inline(__always) func textInputPermitsPolicyEdit<T>(_ flags: T) -> Bool { true }
  @inline(__always) func textInputIsChangeOnly<T>(_ flags: T) -> Bool { false }
  @inline(__always) func beginTextInputChange<T>(_ id: T, _ input: TextInputView) {}
  @inline(__always) func finishTextInputChange<T>(_ id: T, _ input: TextInputView) {}
  @inline(__always) func recordTextInputChangeDraft<T>(
    _ id: T, _ input: TextInputView, _ target: ExactSceneTarget, _ flags: UInt32
  ) {}
  @inline(__always) func clearTextInputChange<T>(_ id: T) {}
  @inline(__always) func textInputChangeDraftPending<T>(_ id: T) -> Bool { false }
  @inline(__always) func textInputFocus<T>(_ input: T, focused: Bool) {}
  @inline(__always) func clearTextInputHeldKeys<T>(_ id: T) {}
  @inline(__always) func clearTextInputPrivateCapture<T>(_ id: T) {}
  @inline(__always) func recordTextInputSink<T>(_ target: T) {}
  @inline(__always) func applyTextInputHints<T>(_ id: T, _ input: TextInputView) -> Bool { false }
  @inline(__always) func textInputAlignmentFor<T>(_ id: T) -> NSTextAlignment? { nil }
  @inline(__always) func applyTextInputDirection<T>(_ id: T, _ input: TextInputView) {}
}
extension SessionView: UITextFieldDelegate {
  #if CANVAS_FIELD_EVENTS || FIELD_KEYS || ((FIELD_CHANGE || FIELD_POLICY) && CAPTURED_SHOWN) || (SCROLL && VIEWPORT)
    func textFieldDidBeginEditing(_ field: UITextField) {
      rememberFloatingSearch(field)
      textInputDidBegin(field)
    }
  #endif
  #if CANVAS_FIELD_EVENTS || FIELD_KEYS || FIELD_INPUT || ACCEPTANCE || (FIELD_POLICY && CAPTURED_SHOWN)
    func textFieldDidEndEditing(_ field: UITextField) {
      #if FIELD_KEYS
        let id = UInt32(clamping: field.tag)
        heldKeys = heldKeys.filter { $0.value != id }
        if let window = field.window as? KeyWindow, window.editing === field {
          window.editing = nil
        }
      #endif
      textInputFocus(field, focused: false)
    }
  #endif
  // UIKit sends this event only when the delegate permits the default Return.
  @objc private func finishPlainField(_ field: UITextField) {
    let id = UInt32(clamping: field.tag)
    guard field.isFirstResponder, field.markedTextRange == nil, field.returnKeyType != .next,
      views[id] === field, let node = snapshot?.node(id), node.flags & SceneFlag.fieldSubmit == 0
    else { return }
    field.resignFirstResponder()
  }
  func installField(_ field: UITextField, inPrompt: Bool = false) {
    field.delegate = self
    if !inPrompt {
      field.addTarget(self, action: #selector(finishPlainField(_:)), for: .editingDidEndOnExit)
    }
    if listensToFieldEdits() {
      field.addTarget(self, action: #selector(edit(_:)), for: .editingChanged)
    }
    #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
      field.addTarget(self, action: #selector(finishFieldChange(_:)), for: .editingDidEnd)
    #endif
  }
  #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
    @objc private func finishFieldChange(_ field: UITextField) {
      finishTextInputChange(UInt32(clamping: field.tag), field)
    }
    func cancelFieldChange(_ id: UInt32) {
      if cancelFieldCompletion(id) {
        changeDrafts[id] = nil
        clearCompositionCapture(id)
        return
      }
      if changeDrafts.removeValue(forKey: id)?.owner != nil { dirtyFields[id] = .some(nil) }
      clearCompositionCapture(id)
    }
    private func discardFieldDraft(_ id: UInt32, retainingCapture: Bool) {
      if let draft = changeDrafts.removeValue(forKey: id), retainingCapture,
        let capture = draft.heldCapture
      {
        retainCompositionCapture(id, capture)
      }
    }
    func beginTextInputChange(_ id: UInt32, _ input: TextInputView) {
      guard views[id] === input, let node = snapshot?.node(id),
        node.flags & SceneFlag.fieldChange != 0
      else { return }
      if fieldCompletion(input, .begin) || node.flags & SceneFlag.fieldInput != 0 { return }
      changeDrafts[id] = FieldChangeDraft(original: readTextInput(id, input), owner: nil)
    }
    func finishTextInputChange(_ id: UInt32, _ input: TextInputView) {
      guard views[id] === input, !fieldCompletion(input, .end),
        let draft = changeDrafts.removeValue(forKey: id),
        let owner = draft.owner
      else { return }
      let value = readTextInput(id, input)
      if draft.original?.utf8.elementsEqual(value.utf8) == true {
        settleFields()
        return
      }
      guard let snapshot, snapshot.acceptsTarget(id, generation: owner.target.generation) else {
        return
      }
      // Only the displayed revision changes. Keep the draft's authority and capture.
      var shown = owner
      shown.target.revision = snapshot.header.revision
      dirtyFields[id] = value
      deliverText(shown, value, capture: draft.capture)
    }
    func recordTextInputChangeDraft(
      _ id: UInt32, _ input: TextInputView, _ target: ExactSceneTarget, _ flags: UInt32
    ) {
      guard let snapshot, flags & SceneFlag.fieldChange != 0 else { return }
      if let atAssignment = composingFields[id]?.atAssignment {
        if atAssignment.utf8.elementsEqual(readTextInput(id, input).utf8) {
          if input.markedTextRange == nil { textInputDidChangeSelection(input) }
          return
        }
        composingFields[id] = nil
      }
      if !input.textInputIsEditing, let owner = snapshot.shown(target) {
        let value = readTextInput(id, input)
        _ = changeDrafts.removeValue(forKey: id)
        dirtyFields[id] = value
        deliverText(owner, value, capture: FieldCapture())
      } else if changeDrafts[id]?.owner == nil, let owner = snapshot.shown(target) {
        changeDrafts[id] = FieldChangeDraft(
          original: changeDrafts[id]?.original ?? fieldValues[id], owner: owner)
      }
    }
    func clearTextInputChange(_ id: UInt32) { changeDrafts[id] = nil }
    func textInputChangeDraftPending(_ id: UInt32) -> Bool { changeDrafts[id]?.owner != nil }
  #endif
  #if FIELD_POLICY
    private func permitsEdit(_ flags: UInt32) -> Bool {
      if flags & SceneFlag.fieldPolicy == 0 { return true }
      return flags & SceneFlag.fieldReadonly == 0
        && flags & (SceneFlag.fieldEditable | SceneFlag.fieldInput | SceneFlag.fieldChange) != 0
    }
    func textInputReadsValue(_ flags: UInt32) -> Bool {
      flags & SceneFlag.fieldPolicy == 0
        || flags & (SceneFlag.fieldLiteral | SceneFlag.fieldComputed) != 0
    }
    func textInputPermitsPolicyEdit(_ flags: UInt32) -> Bool { permitsEdit(flags) }
    func textInputIsChangeOnly(_ flags: UInt32) -> Bool {
      flags & SceneFlag.fieldPolicy != 0 && flags & SceneFlag.fieldInput == 0
    }
    func permitsFieldEdit(_ field: UITextField, continuingComposition: Bool = false) -> Bool {
      let id = UInt32(clamping: field.tag)
      guard views[id] === field, let snapshot, let node = snapshot.node(id),
        !snapshot.fieldInert(id), node.flags & SceneFlag.disabled == 0
      else { return false }
      return (continuingComposition && field.markedTextRange != nil) || permitsEdit(node.flags)
    }
    func textField(
      _ field: UITextField, shouldChangeCharactersIn _: NSRange, replacementString _: String
    ) -> Bool {
      permitsFieldEdit(field, continuingComposition: true)
    }
  #endif
  func retireField(_ id: UInt32, _ field: UITextField) {
    clearUnpostedFieldCapture(field)
    clearEditorState(id, field)
    if field.isSecureTextEntry { field.text = nil }
  }
  func resetRecycledInput(_ id: UInt32, _ view: UIView) {
    if let field = view as? UITextField {
      let composing = field.markedTextRange != nil
      retireField(id, field)
      if !composing { field.text = nil }
    } else if let input = view as? TextInputView {
      let composing = input.markedTextRange != nil
      retireTextInput(id, input)
      input.textInputResetRecycled()
      if !composing { input.textInputText = "" }
    }
  }
  private func clearEditorState(_ id: UInt32, _ input: TextInputView) {
    (fieldValues[id], dirtyFields[id], composingFields[id]) = (nil, nil, nil)
    fieldCompletion(input, .cancel)
    clearTextInputChange(id)
    clearTextInputHeldKeys(id)
    clearTextInputPrivateCapture(id)
  }
  func retireTextInput(_ id: UInt32, _ input: TextInputView) {
    clearEditorState(id, input)
    if input.isSecureTextEntry == true { input.textInputText = "" }
  }
  func readTextInput(_ id: UInt32, _ input: TextInputView) -> String {
    worked("field-read", id)
    return input.textInputText
  }
  func writeTextInput(_ id: UInt32, _ input: TextInputView, _ live: String, _ value: String) {
    guard live != value else { return }
    worked("field-write", id)
    #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
      if fieldCompletion(input, .cancel) { discardFieldDraft(id, retainingCapture: false) }
    #endif
    input.textInputText = value
    clearTextInputPrivateCapture(id)
  }
  func textInputPermitsEdit(_ input: TextInputView, continuingComposition: Bool = false) -> Bool {
    let id = UInt32(clamping: input.tag)
    guard views[id] === input, let snapshot, let node = snapshot.node(id),
      !snapshot.fieldInert(id), node.flags & SceneFlag.disabled == 0,
      node.flags & SceneFlag.editable != 0
    else { return false }
    return (continuingComposition && input.markedTextRange != nil)
      || textInputPermitsPolicyEdit(node.flags)
  }
  func textInputDidBegin(_ input: TextInputView) {
    beginTextInputChange(UInt32(clamping: input.tag), input)
    #if FIELD_KEYS
      (input.window as? KeyWindow)?.editing = input
    #endif
    textInputFocus(input, focused: true)
  }
  func textInputDidEnd(_ input: TextInputView) {
    let id = UInt32(clamping: input.tag)
    finishTextInputChange(id, input)
    clearTextInputHeldKeys(id)
    #if FIELD_KEYS
      if let window = input.window as? KeyWindow, window.editing === input { window.editing = nil }
    #endif
    textInputFocus(input, focused: false)
  }
  func textInputDidChangeSelection(_ input: TextInputView) {
    let id = UInt32(clamping: input.tag)
    fieldCompletion(input, .selection)
    guard composingFields[id] != nil, views[id] === input, input.markedTextRange == nil else {
      return
    }
    DispatchQueue.main.async { [weak self] in
      guard let self, self.views[id] === input, input.markedTextRange == nil,
        let composition = self.composingFields.removeValue(forKey: id)
      else { return }
      self.settleTextInputComposition(id, composition)
    }
  }
  private func settleTextInputComposition(_ id: UInt32, _ composition: FieldComposition) {
    if dirtyFields[id] == nil { dirtyFields[id] = .some(composition.settlementText) }
    settleFields()
  }
  func textInputFace(_ id: UInt32, _ input: TextInputView, _ node: ExactSceneNode) {
    guard let snapshot else { return }
    if applyTextInputHints(id, input) { input.reloadInputViews() }
    let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
    input.textInputApplyStyle(
      font: platformFont(id), adjustsFont: snapshot.font(id) == nil,
      color: ink.map { packedControlColour($0.light, $0.dark) } ?? .label,
      alignment: textInputAlignmentFor(id))
    applyTextInputDirection(id, input)
    guard textInputReadsValue(node.flags) else { return }
    let value = snapshot.text(id)
    guard fieldValues[id]?.utf8.elementsEqual(value.utf8) != true else { return }
    fieldValues[id] = value
    let replacesDraft = !fieldCompletion(input, .assignment)
    if input.markedTextRange != nil {
      if composingFields[id]?.candidate?.utf8.elementsEqual(value.utf8) != true {
        composingFields[id, default: FieldComposition()].atAssignment = readTextInput(id, input)
      }
      if replacesDraft { discardFieldDraft(id, retainingCapture: false) }
      return
    }
    if replacesDraft { discardFieldDraft(id, retainingCapture: false) }
    if dirtyFields[id] != nil {
      dirtyFields[id] = .some(nil)
      return
    }
    writeTextInput(id, input, readTextInput(id, input), value)
  }
  func textInputDidEdit(_ input: TextInputView) {
    let id = UInt32(clamping: input.tag)
    guard let snapshot, views[id] === input, let n = snapshot.node(id) else { return }
    let allowed =
      !snapshot.fieldInert(id) && n.flags & SceneFlag.disabled == 0
      && n.flags & SceneFlag.editable != 0
      && textInputPermitsPolicyEdit(n.flags)
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: id, generation: n.generation)
    guard let session else {
      if allowed { recordTextInputSink(target) }
      return
    }
    if allowed && textInputIsChangeOnly(n.flags) {
      recordTextInputChangeDraft(id, input, target, n.flags)
      return
    }
    worked("field-edit-read", id)
    let (marked, delivered, capture) = (
      input.markedTextRange != nil, input.textInputText, FieldCapture()
    )
    if allowed || marked { fieldCompletion(input, .edit(capture)) }
    if marked || composingFields[id] != nil {
      let repeated = composingFields[id]?.settlementText?.utf8.elementsEqual(delivered.utf8) == true
      if !repeated { composingFields[id] = fieldComposition(delivered, capture) }
      if !marked { textInputDidChangeSelection(input) }
      if repeated { return }
    }
    if !marked || fieldValues[id] != nil { dirtyFields[id] = delivered }
    guard allowed else { return settleFields() }
    recordTextInputSink(target)
    deliverFieldInput(session, target, delivered, capture)
  }
  private func settleTextInput(_ id: UInt32, _ input: TextInputView, _ delivered: String?) {
    if input.markedTextRange != nil {
      if delivered != nil { dirtyFields[id] = nil }
      return
    }
    guard !textInputChangeDraftPending(id) || fieldCompletion(input, .maySettleInput) else {
      return
    }
    dirtyFields[id] = nil
    guard let value = fieldValues[id] else { return }
    let live = readTextInput(id, input)
    if delivered?.utf8.elementsEqual(live.utf8) != false { writeTextInput(id, input, live, value) }
  }
  private func readField(_ id: UInt32, _ field: UITextField) -> String {
    worked("field-read", id)
    return field.text ?? ""
  }
  private func writeField(_ id: UInt32, _ field: UITextField, _ live: String, _ value: String) {
    guard live != value else { return }
    worked("field-write", id)
    if fieldCompletion(field, .cancel) { discardFieldDraft(id, retainingCapture: false) }
    field.text = value
    clearUnpostedFieldCapture(field)
    clearTextInputPrivateCapture(id)
  }
  func fieldEditsQueued(_ session: UnsafeMutableRawPointer) -> Set<UInt32> {
    var queued = Set<UInt32>()
    for id in dirtyFields.keys {
      worked("field-answer", id)
      if let generation = snapshot?.node(id)?.generation,
        exact_session_field_edit_queued(session, id, generation)
      {
        queued.insert(id)
      }
    }
    return queued
  }
  func settleFields() {
    if let session { settleFields(fieldEditsQueued(session)) }
  }
  func settleFields(_ queued: Set<UInt32>) {
    guard acknowledgement == nil else { return }
    for (id, delivered) in dirtyFields where !queued.contains(id) {
      settleField(id, delivered)
      fieldCompletionInputSettled(id)
    }
  }
  private func settleField(_ id: UInt32, _ delivered: String?) {
    worked("field-settle", id)
    guard let field = views[id] as? UITextField else {
      if let input = views[id] as? TextInputView { settleTextInput(id, input, delivered) }
      return
    }
    if field.markedTextRange != nil {
      if delivered != nil { dirtyFields[id] = nil }
      return
    }
    #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
      guard changeDrafts[id]?.owner == nil || fieldCompletion(field, .maySettleInput) else {
        return
      }
    #endif
    dirtyFields[id] = nil
    settleFieldDelivery(id, field)
    guard let value = fieldValues[id] else { return }
    let live = readField(id, field)
    guard delivered?.utf8.elementsEqual(live.utf8) != false else { return }
    writeField(id, field, live, value)
  }
  func textFieldDidChangeSelection(_ field: UITextField) {
    let id = UInt32(clamping: field.tag)
    fieldCompletion(field, .selection)
    guard composingFields[id] != nil, views[id] === field, field.markedTextRange == nil else {
      return
    }
    // Let UIKit finish sending the candidate before applying a held write.
    DispatchQueue.main.async { [weak self] in
      guard let self, self.views[id] === field, field.markedTextRange == nil,
        let composition = self.composingFields.removeValue(forKey: id)
      else { return }
      if self.dirtyFields[id] == nil {
        self.dirtyFields[id] = .some(composition.settlementText)
      }
      self.holdUnpostedFieldCapture(id, field, composition)
      self.settleFields()
    }
  }
  // FieldSubmit supplies the UITextField overload when the plan selects it.
  @inline(__always) private func updateFieldAccessory<T>(_ field: T, refreshing: Bool) -> Bool {
    false
  }
  func fieldFace(_ id: UInt32) {
    guard let snapshot = snapshot, let node = snapshot.node(id) else { return }
    guard let field = views[id] as? UITextField else {
      if let input = views[id] as? TextInputView { textInputFace(id, input, node) }
      return
    }
    applyFieldInsets(field, id)
    var traitsChanged = false
    #if NATIVE_HINTS
      if let r: ExactSceneFieldHints = snapshot.row(id, .fieldhints) {
        let value = stringBytes { count in
          exact_snapshot_side_text(snapshot.raw, SceneTable.fieldhints.rawValue, UInt64(id), count)
        }
        let previousContent = field.textContentType
        let previousSecure = field.isSecureTextEntry
        let wasTraits = [
          field.keyboardType.rawValue, field.returnKeyType.rawValue,
          field.autocapitalizationType.rawValue, field.autocorrectionType.rawValue,
          field.spellCheckingType.rawValue,
        ]
        field.attributedPlaceholder = nil
        field.placeholder = value
        if r.coloured != 0 {
          field.attributedPlaceholder = NSAttributedString(
            string: value, attributes: [.foregroundColor: packedControlColour(r.light, r.dark)])
        }
        field.autocapitalizationType = field_capitalization(r.capitalization)
        field.inputView = r.keyboard == 1 ? UIView(frame: .zero) : nil
        field.keyboardType = field_keyboard(r.keyboard)
        field.returnKeyType = field_returnkey(r.returnkey)
        field.textContentType = fieldContent(r.content)
        field.autocorrectionType = r.correction_off != 0 ? .no : .default
        field.spellCheckingType = r.spelling_off != 0 ? .no : .default
        field.isSecureTextEntry = r.secure != 0
        traitsChanged =
          field.isFirstResponder
          && (previousContent != field.textContentType || previousSecure != field.isSecureTextEntry
            || wasTraits != [
              field.keyboardType.rawValue, field.returnKeyType.rawValue,
              field.autocapitalizationType.rawValue, field.autocorrectionType.rawValue,
              field.spellCheckingType.rawValue,
            ])
      }
    #endif
    if updateFieldAccessory(field, refreshing: true) || traitsChanged { field.reloadInputViews() }
    if !preserveSearchFont(field, snapshot, id) {
      field.adjustsFontForContentSizeCategory = snapshot.font(id) == nil
      field.font = platformFont(id)
    }
    #if TEXT_STYLES
      field.textAlignment =
        textStyle(id).map { $0.alignment == 0 ? .natural : textAlignment($0.alignment - 1) }
        ?? .natural
    #endif
    #if TYPOGRAPHY
      switch writingDirection(id) {
      case .rightToLeft: field.semanticContentAttribute = .forceRightToLeft
      case .leftToRight: field.semanticContentAttribute = .forceLeftToRight
      default: field.semanticContentAttribute = .unspecified
      }
    #endif
    let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
    field.textColor = ink.map { packedControlColour($0.light, $0.dark) } ?? .label
    var readsValue = true
    #if FIELD_POLICY
      readsValue =
        node.flags & SceneFlag.fieldPolicy == 0
        || node.flags & (SceneFlag.fieldLiteral | SceneFlag.fieldComputed) != 0
    #endif
    if readsValue {
      let value = snapshot.text(id)
      let previous = fieldValues[id]
      if previous?.utf8.elementsEqual(value.utf8) != true {
        fieldValues[id] = value
        let replacesDraft = !fieldCompletion(field, .assignment)
        if field.markedTextRange != nil {
          let postponed =
            composingFields[id]?.candidate?.utf8.elementsEqual(value.utf8) != true
          if postponed {
            composingFields[id, default: FieldComposition()].atAssignment = readField(id, field)
          }
          if replacesDraft { discardFieldDraft(id, retainingCapture: postponed) }
        } else {
          if replacesDraft { discardFieldDraft(id, retainingCapture: false) }
          if dirtyFields[id] != nil {
            dirtyFields[id] = .some(nil)
          } else {
            writeField(id, field, readField(id, field), value)
          }
        }
      }
    }
  }
  @objc func edit(_ field: UITextField) {
    let id = UInt32(clamping: field.tag)
    guard let snapshot, views[id] === field, let n = snapshot.node(id) else { return }
    var allowed =
      !snapshot.fieldInert(id) && n.flags & SceneFlag.disabled == 0
      && n.flags & SceneFlag.editable != 0
    #if FIELD_POLICY
      allowed = allowed && permitsEdit(n.flags)
    #endif
    let target = ExactSceneTarget(
      revision: snapshot.header.revision, node: id, generation: n.generation)
    guard let session else {
      #if DEVELOPMENT
        if allowed { textSink?(target) }
      #endif
      return
    }
    #if DEVELOPMENT
      if allowed && field.isSecureTextEntry {
        privateFieldCaptures.insert(id)
      } else if allowed {
        privateFieldCaptures.remove(id)
      }
    #endif
    #if FIELD_POLICY
      if allowed && n.flags & SceneFlag.fieldPolicy != 0 && n.flags & SceneFlag.fieldInput == 0 {
        #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
          var postponedCapture = FieldCapture()
          if n.flags & SceneFlag.fieldChange != 0,
            let atAssignment = composingFields[id]?.atAssignment
          {
            if atAssignment.utf8.elementsEqual(readField(id, field).utf8) {
              if field.markedTextRange == nil { textFieldDidChangeSelection(field) }
              return
            } else {
              postponedCapture = compositionCapture(id, extending: postponedCapture)
              composingFields[id] = nil
            }
          }
          if n.flags & SceneFlag.fieldChange != 0 && !field.isEditing,
            let owner = snapshot.shown(target)
          {
            let value = readField(id, field)
            let capture = changeDrafts.removeValue(forKey: id)?.heldCapture
            dirtyFields[id] = value
            deliverText(owner, value, capture: capture ?? postponedCapture.extending(field))
          } else if n.flags & SceneFlag.fieldChange != 0 {
            if let draft = changeDrafts[id], draft.owner != nil {
              let capture = draft.capture.extending(field)
              if capture.isSecure && !draft.capture.isSecure {
                changeDrafts[id]?.capture = capture
              }
            } else if let owner = snapshot.shown(target) {
              let original = changeDrafts[id]?.original ?? fieldValues[id]
              changeDrafts[id] = FieldChangeDraft(
                original: original, owner: owner, capture: postponedCapture.extending(field))
            }
          }
        #endif
        return
      }
    #endif
    worked("field-edit-read", id)
    let marked = field.markedTextRange != nil
    let delivered = field.text ?? ""
    var capture = FieldCapture.editing(field, allowed: allowed, marked: marked)
    let composition = composingFields[id]
    let composing = marked || composition != nil
    if composing { capture = compositionCapture(id, extending: capture) }
    if allowed || marked { fieldCompletion(field, .edit(capture)) }
    if composing {
      let repeated = composition?.settlementText?.utf8.elementsEqual(delivered.utf8) == true
      if repeated { retainCompositionCapture(id, capture) }
      if !repeated { composingFields[id] = fieldComposition(delivered, capture) }
      if !marked { textFieldDidChangeSelection(field) }
      if repeated { return }
    }
    if !marked || fieldValues[id] != nil { dirtyFields[id] = delivered }
    guard allowed else {
      settleFields()
      return
    }
    recordTextInputSink(target)
    deliverFieldInput(session, target, delivered, capture)
  }
  #if CAPTURED_SHOWN || CANVAS_FIELD_EVENTS
    @discardableResult func deliverText(
      _ shown: ShownTarget, _ value: String, capture: FieldCapture
    ) -> Bool {
      guard let session else { return false }
      var target = shown.target
      var queued = false
      let accepted = Array(value.utf8).withUnsafeBufferPointer {
        postFieldText(
          session, &target, shown.authority.raw, $0.baseAddress, $0.count, capture, &queued)
      }
      if !accepted { refuse(sessionError()) }
      if queued {
        consumeQueuedFieldCapture(target.node, capture)
        rememberFieldDelivery(target.node, value)
        runPosted(shown: true)
      }
      if !queued && postedRuns == 0 { settleFields() }
      return queued
    }
  #endif
}
