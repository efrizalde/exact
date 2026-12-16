import AppKit
import Foundation

/// The platform can ask about a drag many times without dropping. Resolve just the hit
/// chain against the latest publication, and read the pasteboard payload only on drop.
@MainActor
final class MacDragDropHost {
  weak var host: SessionView?
  private let acceptedTypes: [NSPasteboard.PasteboardType] = [.string, .fileURL]
  private(set) var dropCount = 0

  func register(on view: NSView) {
    view.registerForDraggedTypes(acceptedTypes)
  }

  private func copyLocation(_ sender: NSDraggingInfo, in view: SessionView) -> NSPoint? {
    guard sender.draggingSourceOperationMask.contains(.copy),
      sender.draggingPasteboard.availableType(from: acceptedTypes) != nil,
      view.activePointerRoot(in: sender.draggingDestinationWindow) != nil
    else { return nil }
    return sender.draggingLocation
  }

  private func target(_ point: NSPoint?, in view: SessionView) -> ExactSceneTarget? {
    guard let point, view.session != nil, let snapshot = view.snapshot else { return nil }
    var hit = view.contentHit(at: point)
    while let current = hit, current !== view {
      let id: UInt32
      if let field = current as? SceneTextField, field.isEditable, field.isEnabled,
        !field.isComposing
      {
        id = field.nodeId
      } else if let area = current as? SceneTextAreaScroll, area.textArea.isEditable,
        !area.textArea.hasMarkedText()
      {
        id = area.textArea.nodeId
      } else {
        hit = current.superview
        continue
      }
      guard view.views[id] === current, !current.isHiddenOrHasHiddenAncestor,
        let node = snapshot.node(id), node.kind == SceneKind.field.rawValue,
        node.flags & (SceneFlag.disabled | SceneFlag.fieldReadonly) == 0,
        !snapshot.inert(id), snapshot.acceptsTarget(id, generation: node.generation)
      else { return nil }
      return ExactSceneTarget(
        revision: snapshot.header.revision, node: id, generation: node.generation)
    }
    return nil
  }

  func validateDrag(_ sender: NSDraggingInfo, in view: SessionView) -> NSDragOperation {
    target(copyLocation(sender, in: view), in: view) == nil ? [] : .copy
  }

  func performDrop(_ sender: NSDraggingInfo, in view: SessionView) -> Bool {
    insert(in: view, location: { self.copyLocation(sender, in: view) }) {
      let pb = sender.draggingPasteboard
      if let urls = pb.readObjects(
        forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        as? [URL], !urls.isEmpty
      {
        return urls.map(\.path).joined(separator: "\n")
      }
      return pb.string(forType: .string)
    }
  }

  func insert(in view: SessionView, location: () -> NSPoint?, read: () -> String?) -> Bool {
    guard let original = target(location(), in: view), let control = view.views[original.node],
      let text = read(), !text.isEmpty
    else { return false }
    // Both the pasteboard provider and a focus change can reenter the session.
    func currentTarget(_ point: NSPoint?) -> ExactSceneTarget? {
      guard let current = target(point, in: view),
        current.node == original.node, current.generation == original.generation,
        view.views[current.node] === control
      else { return nil }
      return current
    }
    guard currentTarget(location()) != nil else { return false }
    let field = control as? SceneTextField
    let area = (control as? SceneTextAreaScroll)?.textArea
    guard let responder = area as NSView? ?? field,
      let window = control.window, view.activePointerRoot(in: window) != nil,
      window.makeFirstResponder(responder),
      let point = location(), let live = currentTarget(point),
      view.activePointerRoot(in: window) != nil, let editor = area ?? field?.activeEditor,
      window.firstResponder === editor, !editor.hasMarkedText()
    else { return false }
    let index = editor.characterIndexForInsertion(at: editor.convert(point, from: nil))
    guard index != NSNotFound else { return false }
    func insertText() {
      editor.allowsUndo = true
      editor.breakUndoCoalescing()
      editor.insertText(text, replacementRange: NSRange(location: index, length: 0))
      editor.breakUndoCoalescing()
      dropCount += 1
    }
    // A change-only field keeps the drop in its native draft until the usual commit.
    if field?.changeOnly == true || area?.changeOnly == true {
      insertText()
      return true
    }
    let (source, offset) = area?.sourceForInsertion(at: index) ?? (editor.string, index)
    let merged = MacDrop.inserting(text, into: source, at: offset)
    return MacDrop.commit(live, text: merged) { target, value in
      guard let snapshot = view.snapshot, let session = view.session,
        postAppText(session, target, value, snapshot)
      else { return false }
      // Record one undoable native insertion only after the session accepts the complete value.
      // Suppress the normal edit callback because that would post the same change twice.
      field?.writingValue = true
      area?.writingValue = true
      insertText()
      field?.writingValue = false
      area?.writingValue = false
      field?.lastAuthoredValue = editor.string
      area?.lastAuthoredValue = value
      area?.formatting?.refresh()
      view.take()
      return true
    }
  }
}
