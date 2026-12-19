import UIKit

final class FieldChecks {
  weak var host: SessionView?
  var stage = 0, comparisons = 0, failures: [String] = []
  init(_ host: SessionView) {
    self.host = host
    DispatchQueue.main.async { self.next() }
  }
  @MainActor func next() {
    guard let host = host, host.acknowledgement == nil, let snapshot = host.snapshot,
      let field = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
        $0.accessibilityLabel == "Name"
      })
    else {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { self.next() }
      return
    }
    let rtl = CommandLine.arguments.contains("--rtl")
    let direction: UISemanticContentAttribute = rtl ? .forceRightToLeft : .forceLeftToRight
    field.semanticContentAttribute = direction
    let expected = UITextField(frame: field.frame)
    expected.semanticContentAttribute = direction
    expected.font = field.font
    expected.placeholder = ["Your name", "Full name", ""][stage]
    expected.autocapitalizationType = [.words, .allCharacters, .sentences][stage]
    expected.textContentType = [UITextContentType.name, nil, nil][stage]
    expected.autocorrectionType = stage == 1 ? .no : .default
    expected.spellCheckingType = stage == 1 ? .no : .default
    expected.returnKeyType = [.next, .send, .done][stage]
    expected.keyboardType = [.default, .emailAddress, .default][stage]
    expected.isSecureTextEntry = false
    host.addSubview(expected)
    expected.layoutIfNeeded()
    defer { expected.removeFromSuperview() }
    func placeholderInk(_ field: UITextField) -> UIColor? {
      guard let value = field.attributedPlaceholder, value.length > 0 else { return nil }
      return value.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor
    }
    func sameInk(_ a: UITextField, _ b: UITextField) -> Bool {
      func components(_ field: UITextField) -> [CGFloat]? {
        guard let ink = placeholderInk(field)?.resolvedColor(with: host.traitCollection) else {
          return nil
        }
        var r: CGFloat = 0
        var g: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        guard ink.getRed(&r, green: &g, blue: &b, alpha: &a) else { return nil }
        return [r, g, b, a]
      }
      let x = components(a)
      let y = components(b)
      if x == nil || y == nil { return x == y }
      return zip(x!, y!).allSatisfy { abs($0 - $1) < 0.000001 }
    }
    let rows: [(String, Bool)] = [
      (
        "direction",
        field.effectiveUserInterfaceLayoutDirection == (rtl ? .rightToLeft : .leftToRight)
      ),
      ("placeholder", field.placeholder == expected.placeholder),
      ("capitalization", field.autocapitalizationType == expected.autocapitalizationType),
      ("content", field.textContentType == expected.textContentType),
      ("correction", field.autocorrectionType == expected.autocorrectionType),
      ("spellcheck", field.spellCheckingType == expected.spellCheckingType),
      ("return", field.returnKeyType == expected.returnKeyType),
      ("keyboard", field.keyboardType == expected.keyboardType),
      ("secure", field.isSecureTextEntry == expected.isSecureTextEntry),
      ("platform placeholder colour", sameInk(field, expected)),
    ]
    let insets = [
      UIEdgeInsets(top: 14, left: 14, bottom: 14, right: 14),
      UIEdgeInsets(top: 3, left: 19, bottom: 5, right: 7),
      .zero,
    ][stage]
    let content = field.bounds.inset(by: insets)
    if host.seeded("field-drops-insets") {
      (field as? InsetTextField)?.contentInsets = .zero
    }
    for (name, actual, reference) in [
      ("text", field.textRect(forBounds: field.bounds), expected.textRect(forBounds: content)),
      (
        "editing", field.editingRect(forBounds: field.bounds),
        expected.editingRect(forBounds: content)
      ),
      (
        "placeholder", field.placeholderRect(forBounds: field.bounds),
        expected.placeholderRect(forBounds: content)
      ),
    ] {
      comparisons += 1
      if actual != reference {
        failures.append("stage \(stage) \(name) rect \(actual), expected \(reference)")
      }
    }
    for (name, equal) in rows {
      comparisons += 1
      if !equal { failures.append("stage \(stage) \(name)") }
    }
    if let tinted = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
      $0.accessibilityLabel == "Tinted"
    }) {
      let reference = UITextField(frame: tinted.frame)
      reference.placeholder = "Hint"
      if stage < 2 {
        reference.attributedPlaceholder = NSAttributedString(
          string: "Hint",
          attributes: [
            .foregroundColor: stage == 0
              ? UIColor(red: 1, green: 0, blue: 0, alpha: 128 / 255) : UIColor.blue
          ])
      }
      host.addSubview(reference)
      reference.layoutIfNeeded()
      defer { reference.removeFromSuperview() }
      comparisons += 1
      if !sameInk(tinted, reference) { failures.append("stage \(stage) placeholder colour") }
    } else {
      failures.append("tinted field missing")
    }
    if let draft = host.views.values.compactMap({ $0 as? UITextField }).first(where: {
      $0.accessibilityLabel == "Draft"
    }) {
      draft.semanticContentAttribute = direction
      draft.layoutIfNeeded()
      if stage == 0 { draft.text = "local edit" }
      comparisons += 4
      if draft.effectiveUserInterfaceLayoutDirection != (rtl ? .rightToLeft : .leftToRight) {
        failures.append("stage \(stage) wrong draft direction")
      }
      if (draft is UISearchTextField) != (stage == 1) {
        failures.append("stage \(stage) wrong editor class")
      }
      if draft.window == nil || draft.bounds.isEmpty {
        failures.append("stage \(stage) detached editor")
      }
      if draft.text != "local edit" { failures.append("stage \(stage) lost draft") }
    } else {
      failures.append("draft field missing")
    }
    if stage < 2 {
      stage += 1
      let id = snapshot.all.first { host.views[$0] is UIButton }!
      host.press(host.views[id] as! UIControl)
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.next() }
    } else {
      let row: [String: Any] = ["failures": failures, "comparisons": comparisons]
      let path = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("fields.json")
      try! JSONSerialization.data(withJSONObject: row).write(to: path, options: .atomic)
    }
  }
}
