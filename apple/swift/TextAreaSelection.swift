import UIKit

@MainActor
func reportTextAreaSelection(_ area: SceneTextArea) {
  guard let host = area.textInputHost, area.isFirstResponder, area.markedTextRange == nil else {
    return
  }
  let id = UInt32(clamping: area.tag)
  let range = area.selectedRange
  reportFieldSelection(area, host, id) { editor, host, scene, _ in
    guard host.views[id] === editor, !scene.fieldInert(id), editor.isFirstResponder,
      editor.markedTextRange == nil, editor.selectedRange == range, range.location != NSNotFound,
      let request = fieldSelectionRequest(range.location, NSMaxRange(range)),
      let target = scene.nativeTarget(id)
    else { return }
    host.nativeInput(target, .fieldselection, request: request, value: editor.textInputText)
  }
}
