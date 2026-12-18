import UIKit

private final class SubmitObservation {
  static let key = unsafeBitCast(SubmitObservation.self, to: UnsafeRawPointer.self)
}
extension UITextField {
  @objc fileprivate func submitFromAccessory() {
    guard isFirstResponder else { return }
    _ = (textInputHost as UITextFieldDelegate? ?? delegate)?.textFieldShouldReturn?(self)
  }
}
extension SessionView {
  @objc func textFieldShouldBeginEditing(_ field: UITextField) -> Bool {
    _ = updateFieldAccessory(field, refreshing: false)
    return true
  }
  func updateFieldAccessory(_ field: UITextField, refreshing: Bool) -> Bool {
    if refreshing && !field.isFirstResponder {
      return false
    }
    let id = UInt32(clamping: field.tag)
    let submits = (snapshot?.node(id)?.flags ?? 0) & SceneFlag.fieldSubmit != 0
    let pad = field.keyboardType == .numberPad || field.keyboardType == .decimalPad
    guard field.traitCollection.userInterfaceIdiom == .phone, field.inputView == nil,
      field.textContentType != .oneTimeCode, pad, submits
    else {
      guard field.inputAccessoryView != nil else { return false }
      field.inputAccessoryView = nil
      return true
    }
    // The keyboard window does not inherit the field's accent color.
    if let accessory = field.inputAccessoryView {
      if accessory.tintColor != field.tintColor { accessory.tintColor = field.tintColor }
      return false
    }
    let toolbar = UIToolbar()
    toolbar.tintColor = field.tintColor
    let done = UIBarButtonItem(
      barButtonSystemItem: pad && submits ? .done : .cancel, target: field,
      action: #selector(UITextField.submitFromAccessory))
    toolbar.items = [
      UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil), done,
    ]
    toolbar.sizeToFit()
    field.inputAccessoryView = toolbar
    return true
  }
  func rememberFieldDelivery(_ id: UInt32, _ value: String) {
    guard let field = views[id] as? UITextField,
      let node = snapshot?.node(id), node.flags & SceneFlag.fieldSubmit != 0
    else { return }
    clearUnpostedFieldCapture(field)
    if fieldValues[id] != nil { dirtyFields[id] = value }
    objc_setAssociatedObject(field, SubmitObservation.key, value, .OBJC_ASSOCIATION_COPY_NONATOMIC)
  }
  func settleFieldDelivery(_ id: UInt32, _ field: UITextField) {
    if fieldValues[id] != nil {
      objc_setAssociatedObject(field, SubmitObservation.key, nil, .OBJC_ASSOCIATION_COPY_NONATOMIC)
    }
  }
  @objc func textFieldShouldReturn(_ field: UITextField) -> Bool {
    let id = UInt32(clamping: field.tag)
    if fieldCompletion(field, .returnKey) {
      return field.markedTextRange != nil
        || (snapshot?.node(id)?.flags ?? 0) & SceneFlag.fieldSubmit == 0
    }
    guard views[id] === field, session != nil, let snapshot, let node = snapshot.node(id),
      node.flags & SceneFlag.fieldSubmit != 0, !snapshot.fieldInert(id),
      field.isEnabled, field.markedTextRange == nil,
      let shown = snapshot.shown(
        ExactSceneTarget(
          revision: snapshot.header.revision,
          node: id, generation: node.generation))
    else { return true }
    let value = field.text ?? ""
    #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
      guard
        settleReturnFieldInput(
          field, value, shown, flags: node.flags, capture: changeDrafts[id]?.heldCapture)
      else { return false }
      if changeDrafts[id] != nil {
        changeDrafts[id] = FieldChangeDraft(original: value, owner: nil)
      }
    #else
      guard settleReturnFieldInput(field, value, shown, flags: node.flags, capture: nil) else {
        return false
      }
    #endif
    deliverFieldSubmit(shown)
    return false
  }

  func settleReturnFieldInput(
    _ field: UITextField, _ value: String, _ shown: ShownTarget, flags: UInt32,
    capture: FieldCapture?
  ) -> Bool {
    let id = shown.target.node
    let observed = objc_getAssociatedObject(field, SubmitObservation.key) as? String
    let pending = dirtyFields[id] != nil || composingFields[id] != nil
    let last = pending ? observed ?? fieldValues[id] : fieldValues[id] ?? observed
    let heldComposition = composingFields[id]?.candidate.map { _ in
      compositionCapture(id, extending: FieldCapture())
    }
    return flags & (SceneFlag.fieldInput | SceneFlag.fieldChange) == 0
      || (last ?? "").utf8.elementsEqual(value.utf8)
      || deliverText(
        shown, value,
        capture: capture ?? heldComposition ?? unpostedFieldCapture(field, matching: value)
          ?? FieldCapture().extending(field))
  }

  func deliverFieldSubmit(_ shown: ShownTarget) {
    guard let session else { return }
    var target = shown.target
    var queued = false
    if !postFieldSubmit(session, &target, shown.authority.raw, &queued) {
      refuse(sessionError())
    }
    if queued { runPosted(shown: true) }
  }
}
