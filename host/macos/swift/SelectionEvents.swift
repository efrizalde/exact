import AppKit

@MainActor protocol MacSelectionSource {
  func sourceSelection(_ range: NSRange) -> (String, NSRange)
}

@MainActor final class MacSelections {
  weak var active: MacSelectionWatch?
  var revision: UInt64 = 0

  @discardableResult func post(
    _ host: SessionView, _ scene: Snapshot, _ node: ExactSceneNode, _ event: SceneNativeEvent,
    _ record: String
  ) -> Bool {
    guard !host.retired, host.snapshot === scene, let session = host.session else { return false }
    let target = ExactSceneTarget(
      revision: scene.header.revision, node: node.node, generation: node.generation)
    revision += 1
    guard postAppNativeEventWithRequest(session, target, event.rawValue, revision, record, scene)
    else { return false }
    host.take()
    return true
  }
}

@MainActor func refreshAppSelection(_ host: SessionView) {
  if macMeasuresRanges { host.editorData.selections.active?.refresh() }
}

@MainActor final class MacSelectionWatch: NSObject {
  private weak var host: SessionView?
  private weak var owner: NSView?
  private weak var editor: NSTextView?
  private var id: UInt32 = 0
  private var generation: UInt32 = 0
  private var paragraph = false
  private var scheduled = false
  private var changed = false
  private var last: NSRange?
  var saved: NSRange?
  var direction = "none"

  func reset() {
    saved = nil
    direction = "none"
  }

  func bind(
    _ host: SessionView, _ id: UInt32, _ view: NSView, _ editor: NSTextView?, paragraph: Bool
  ) {
    guard let node = host.snapshot?.node(id) else { return }
    let replaced = owner !== view || self.id != id || generation != node.generation
    if replaced {
      reset()
      last = nil
      changed = false
    }
    guard replaced || self.editor !== editor else { return }
    self.host = host
    self.id = id
    self.owner = view
    self.editor = editor
    generation = node.generation
    self.paragraph = paragraph
    let center = NotificationCenter.default
    center.removeObserver(self)
    guard let editor else { return }
    center.addObserver(
      self, selector: #selector(selectionChanged), name: NSTextView.didChangeSelectionNotification,
      object: editor)
    center.addObserver(
      self, selector: #selector(ended), name: NSText.didEndEditingNotification, object: editor)
  }

  private func observeClips(_ editor: NSTextView?) {
    guard macMeasuresRanges else { return }
    let center = NotificationCenter.default
    let name = NSView.boundsDidChangeNotification
    center.removeObserver(self, name: name, object: nil)
    guard let editor else { return }
    let ancestors = sequence(first: editor as NSView, next: { $0.superview })
    for case let clip as NSClipView in ancestors {
      clip.postsBoundsChangedNotifications = true
      center.addObserver(self, selector: #selector(refresh), name: name, object: clip)
    }
  }

  func focus(_ host: SessionView?, _ id: UInt32, _ field: NSView, _ editor: NSTextView?) {
    guard let host, let editor else { return }
    bind(host, id, field, editor, paragraph: false)
    if let saved, !editor.hasMarkedText(), NSMaxRange(saved) <= editor.string.utf16.count {
      editor.setSelectedRange(saved)
    }
    selectionChanged()
  }

  private var current: Bool {
    guard let host, let owner, !host.retired,
      host.snapshot?.node(id)?.generation == generation,
      (appSearchField(host, id) ?? host.views[id]) === owner
    else { return false }
    if let line = owner as? NSTextField { return line.currentEditor() === editor }
    return editor?.isDescendant(of: owner) == true
  }

  @objc private func ended() {
    observeClips(nil)
    if host?.editorData.selections.active === self { refresh() }
  }

  @objc func selectionChanged() {
    guard current, let editor else { return }
    if editor.hasMarkedText() {
      changed = false
      refresh()
      return
    }
    let range = editor.selectedRange()
    selected(range, direction: saved == range ? direction : "none")
  }

  func selected(_ range: NSRange, direction: String) {
    changed = changed || range != last || direction != self.direction
    self.direction = direction
    saved = range
    refresh()
  }

  @objc func refresh() {
    guard !scheduled else { return }
    scheduled = true
    DispatchQueue.main.async { [weak self] in self?.send() }
  }

  private func send() {
    scheduled = false
    guard current, let host, let scene = host.snapshot,
      let owner, let node = scene.node(id), host.acceptsMacEditor(node, scene)
    else { return observeClips(nil) }
    let active = editor != nil && editor?.window?.firstResponder === editor
    let secure = owner is NSSecureTextField
    let marked = editor?.hasMarkedText() == true
    let value = editor?.string ?? (owner as? NSTextField)?.stringValue ?? ""
    let range = editor?.selectedRange() ?? saved ?? NSRange()
    guard range.location != NSNotFound, NSMaxRange(range) <= value.utf16.count else { return }
    let notify = changed && !marked
    let (source, offsets) =
      (editor as? MacSelectionSource)?.sourceSelection(range) ?? (value, range)
    // The worker can have published the controlled echo before AppKit takes it.
    if notify, macCoreOffMain, node.flags & SceneFlag.fieldInput != 0, !macEditsSettled(host),
      !source.utf8.elementsEqual(scene.text(id).utf8), host.sessionError().isEmpty
    {
      scheduled = true
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(2)) { [weak self] in
        self?.send()
      }
      return
    }
    changed = false
    if !notify && !macMeasuresRanges { return }
    let measured = !secure && (active || paragraph && range.length > 0)
    observeClips(measured ? editor : nil)
    if active { host.editorData.selections.active = self }
    if notify { last = range }
    var record =
      "\(offsets.location) \(NSMaxRange(offsets)) \(direction) \(notify ? "change" : "measure")"
    if !marked, let editor, measured {
      for rect in bounds(editor, range, host) {
        record += " \(rect.minX) \(rect.minY) \(rect.width) \(rect.height)"
      }
    }
    record += "\n"
    if !secure && !marked {
      record += paragraph ? (value as NSString).substring(with: range) : source
    } else if marked {
      record = "0 0 none measure\n"
    }
    host.editorData.selections.post(host, scene, node, .selectionchange, record)
  }

  private func bounds(_ editor: NSTextView, _ range: NSRange, _ host: SessionView) -> [NSRect] {
    guard macMeasuresRanges || paragraph, !editor.isHiddenOrHasHiddenAncestor,
      let window = editor.window
    else { return [] }
    if editor.isFieldEditor {
      var actual = NSRange()
      let screen = editor.firstRect(forCharacterRange: range, actualRange: &actual)
      guard actual == range, screen.height > 0 else { return [] }
      var local = editor.convert(window.convertFromScreen(screen), from: nil)
      guard editor.visibleRect.intersects(local.insetBy(dx: -0.5, dy: 0)) else { return [] }
      if range.length == 0 { local.size.width = 0 }
      return [editor.convert(local, to: host)]
    }
    guard let layout = editor.textLayoutManager, let content = layout.textContentManager,
      let start = content.location(content.documentRange.location, offsetBy: range.location),
      let end = content.location(start, offsetBy: range.length),
      let span = NSTextRange(location: start, end: end)
    else { return [] }
    if let visible = layout.textViewportLayoutController.viewportRange,
      start.compare(visible.location) == .orderedAscending
        || end.compare(visible.endLocation) == .orderedDescending
    {
      return []
    }
    let origin = editor.textContainerOrigin
    var rects = [NSRect]()
    var complete = true
    layout.enumerateTextSegments(in: span, type: .selection, options: [.rangeNotRequired]) {
      _, box, _, _ in
      var local = box.offsetBy(dx: origin.x, dy: origin.y)
      if range.length == 0 { local.size.width = 0 }
      guard rects.count < 256, local.height > 0,
        editor.visibleRect.intersects(local.insetBy(dx: -0.5, dy: 0))
      else {
        complete = false
        return false
      }
      rects.append(editor.convert(local, to: host))
      return true
    }
    return complete ? rects : []
  }
}
