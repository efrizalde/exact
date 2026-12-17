import UIKit

struct ExactScenePaint: Equatable {
  var background_light: UInt32 = 11
  var background_dark: UInt32 = 22
  var border: UInt32 = 33
}

struct InspectorPaintProbe {
  var implicit_backgrounds: UInt32 = 3
  var scroll: UInt32 = 41
  var paint = ExactScenePaint()
  var applied: [UInt32: ExactScenePaint] = [:]
  var calls: [UInt32] = []
}

extension SessionView {
  func chrome(_ id: UInt32) -> InspectorPaintProbe? { paintProbe }

  func style(_ id: UInt32) {
    var paint = paintProbe.paint
    adjustInspectorPaint(self, id, &paint)
    paintProbe.applied[id] = paint
    paintProbe.calls.append(id)
  }

  func checkInspectorPaint(_ info: ExactSceneEntry, _ check: (Bool, String) -> Void) {
    guard let (panel, _) = inspectorChrome(self) else {
      check(false, "missing inspector for paint")
      return
    }
    let clear = ExactScenePaint(background_light: 0, background_dark: 0)
    check(
      paintProbe.applied[info.node] == clear && paintProbe.applied[41] == clear,
      "opaque inspector defaults")
    paintProbe.calls.removeAll()
    refreshInspectorPaint(self, panel, info)
    check(paintProbe.calls.isEmpty, "unchanged inspector repainted")
    paintProbe.paint.background_dark += 1
    style(info.node)
    style(30)
    check(
      paintProbe.applied[info.node] == clear && paintProbe.applied[30] == paintProbe.paint,
      "paint delta covered inspector or erased detail")
    paintProbe.scroll = 42
    paintProbe.calls.removeAll()
    refreshInspectorPaint(self, panel, info)
    check(
      paintProbe.calls == [41, 42] && paintProbe.applied[41] == paintProbe.paint
        && paintProbe.applied[42] == clear, "inspector lost replacement scroll")
    paintProbe.implicit_backgrounds = 1
    refreshInspectorPaint(self, panel, info)
    check(
      paintProbe.applied[42] == paintProbe.paint && paintProbe.applied[info.node] == clear,
      "authored list lost fill")
    paintProbe.implicit_backgrounds = 2
    refreshInspectorPaint(self, panel, info)
    check(
      paintProbe.applied[info.node] == paintProbe.paint && paintProbe.applied[42] == clear,
      "authored route lost fill")
    paintProbe.implicit_backgrounds = 3
    paintProbe.scroll = 41
    refreshInspectorPaint(self, panel, info)
    refreshInspectorPaint(self, UINavigationController(), nil)
    check(
      paintProbe.applied[info.node] == clear && paintProbe.applied[41] == clear,
      "late release erased new inspector")
  }

  func checkSheetPaint(_ info: ExactSceneEntry, _ check: (Bool, String) -> Void) {
    check(
      paintProbe.applied[info.node] == paintProbe.paint
        && paintProbe.applied[41] == paintProbe.paint,
      "sheet did not restore current fills")
    let id = info.node
    let content = controllers[info.visit]!.view!
    var sheet = info
    sheet.modal_group = 7
    sheet.column = 0
    sheet.presentation = ScenePresentation.sheet.rawValue
    entryByNode[id] = sheet
    let layer = CALayer()
    layers[id] = layer
    defer {
      layers[id] = nil
      entryByNode[id] = info
      paintProbe.implicit_backgrounds = 3
    }
    for color in [UIColor.blue, UIColor.yellow] {
      layer.backgroundColor = color.cgColor
      paintInspectorSheet(self, id)
      check(content.backgroundColor?.cgColor == color.cgColor, "sheet safe band lost default fill")
    }
    content.backgroundColor = .systemBackground
    paintProbe.implicit_backgrounds = 2
    paintInspectorSheet(self, id)
    check(content.backgroundColor == .systemBackground, "authored route filled sheet margins")
    paintProbe.implicit_backgrounds = 3
    layer.cornerRadius = 12
    paintInspectorSheet(self, id)
    check(content.backgroundColor == .systemBackground, "rounded route filled sheet margins")
    layer.cornerRadius = 0
    layer.opacity = 0.5
    paintInspectorSheet(self, id)
    check(content.backgroundColor == .systemBackground, "faded route filled sheet margins")
    layer.opacity = 1
    paintInspectorSheet(self, id)
    layers[id] = nil
    paintInspectorSheet(self, id)
    check(
      content.backgroundColor == .systemBackground, "removed route fill stayed in sheet margins")
  }
}
