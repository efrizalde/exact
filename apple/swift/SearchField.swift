import UIKit

@MainActor func singleLineFieldType(_ view: SessionView, _ node: ExactSceneNode) -> UIView.Type {
  let id = node.node
  if let held = view.views[id] as? UITextField,
    nativeSearchField(held) || held.markedTextRange != nil
  {
    return type(of: held)
  }
  if node.flags & SceneFlag.fieldBare == 0,
    let r: ExactSceneFieldHints = view.snapshot?.row(id, .fieldhints), r.search != 0
  {
    return SessionView.PlatformSearchField.self
  }
  return SessionView.PlatformTextField.self
}

@inline(__always) func tracksFieldSwaps(_: SessionView) -> Bool { true }

// A hint can replace an editor without changing its frame or generation.
@MainActor func finishFieldSwap(
  _ view: SessionView, _ previous: UIView?, _ id: UInt32,
  _ gates: inout Set<UInt32>, _ geometry: inout [UInt32], _ replaced: inout [UInt32]
) {
  guard let old = previous as? UITextField, let field = view.views[id] as? UITextField else {
    return
  }
  gates.insert(id)
  geometry.append(id)
  replaced.append(id)
  if !old.isSecureTextEntry, let node = view.snapshot?.node(id),
    !view.textInputReadsValue(node.flags)
  {
    field.text = old.text
  }
}
