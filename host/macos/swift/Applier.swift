import AppKit
import QuartzCore

/// Cumulative device-pixel edge snapping (1/64 pt layout units snapped half-up to backing scale)
/// so adjacent boxes never hairline-gap on Retina or 1x displays (`LLP 1252` D1/D4).
struct PixelGrid {
  let scale: CGFloat
  func snap(_ value: CGFloat) -> CGFloat {
    guard scale > 0 else { return value }
    return floor(value * scale + 0.5) / scale
  }
  func changesAlignment(from old: ExactSceneNode, to new: ExactSceneNode) -> Bool {
    let dx = CGFloat(new.x) - CGFloat(old.x)
    let dy = CGFloat(new.y) - CGFloat(old.y)
    return snap(dx) != dx || snap(dy) != dy
  }
  func snapRect(_ frame: CGRect, origin: CGPoint) -> CGRect {
    // Placement already includes the local offset in the absolute origin.
    let x0 = snap(origin.x)
    let y0 = snap(origin.y)
    return CGRect(
      x: x0 - snap(origin.x - frame.minX), y: y0 - snap(origin.y - frame.minY),
      width: max(0, snap(origin.x + frame.width) - x0),
      height: max(0, snap(origin.y + frame.height) - y0))
  }
}

// Changes to a caption or option can affect its control. Refresh scroll
// extents even when the container's own geometry did not change.
func includeMacOwners(
  _ set: inout Set<UInt32>, _ placement: inout Set<UInt32>,
  parent: (UInt32) -> Int64, node: (UInt32) -> ExactSceneNode?
) {
  let shared = set.count > 1
  var seekingButton = Set<UInt32>()
  var aboveButton = Set<UInt32>()
  for id in set {
    var at = parent(id)
    var foundButton = false
    while at >= 0 {
      let aid = UInt32(at)
      // Each path needs only its nearest button but every enclosing scroll and select.
      // A sibling can reach this ancestor without passing through the same button.
      if shared {
        if foundButton {
          if !aboveButton.insert(aid).inserted { break }
        } else if !seekingButton.insert(aid).inserted {
          break
        }
      }
      if let pn = node(aid) {
        if MacInlineRuns.enabled && pn.kind == SceneKind.text.rawValue { set.insert(aid) }
        // An option can change its title or availability without changing the select's value.
        if isFormControlSceneKind(pn.kind) && pn.kind == SceneKind.select.rawValue {
          set.insert(aid)
        }
        if !foundButton && pn.kind == SceneKind.button.rawValue {
          set.insert(aid)
          foundButton = true
        }
        if pn.kind == SceneKind.scroll.rawValue || (pn.flags & SceneFlag.scrolls) != 0 {
          placement.insert(aid)
        }
      }
      at = parent(aid)
    }
  }
}

extension SessionView {
  func apply(_ revision: Revision) throws {
    let whole = revision.header.whole != 0
    let removed =
      revision.removals
      .filter { $0.table == SceneTable.node.rawValue }
      .map { UInt32(truncatingIfNeeded: $0.key) }

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }

    if snapshot == nil { snapshot = Snapshot() }
    guard let snapshot else { return }
    let recyclePlan = prepareAppRowRecycle(self, snapshot, revision, removed)
    // If a revision is about to remove/recycle the currently hovered node, deliver `hover-leave`
    // against the still-live pre-apply snapshot so app hover state never sticks (`Wave 5d Bug #6`).
    if let hov = hoveredNode, let session, let hNode = snapshot.node(hov),
      (hNode.flags & SceneFlag.nativeHover) != 0,
      (hNode.flags & SceneFlag.disabled) == 0, !snapshot.inert(hov)
    {
      let removedSet = Set(removed)
      let removedInWhole = whole && !revision.nodes.contains(where: { $0.node == hov })
      if removedSet.contains(hov) || appRowRecycleContainsOld(recyclePlan, hov) || removedInWhole {
        hoveredNode = nil
        let hTarget = ExactSceneTarget(
          revision: snapshot.header.revision, node: hov, generation: hNode.generation)
        _ = postAppNativeEvent(session, hTarget, 8, "", snapshot)
      }
    }
    var transitions = MacTransitions(self, snapshot, revision)
    var focusTopologyChanged = whole || !removed.isEmpty || macTabRanksChanged(revision)
    var inertRoots: [UInt32] = []
    var accessibilityRoots: [UInt32] = []
    var reorderedParents: [UInt32] = []
    var placementSet = Set<UInt32>()
    var movedParents = Set<UInt32>()
    let grid = PixelGrid(scale: textScale)
    let newScale = grid.scale != placementScale
    var resnapRoots: [UInt32] = []
    if !whole {
      let children = revision.children
      let focusFlags =
        SceneFlag.disabled | SceneFlag.focusable | SceneFlag.pressable
        | SceneFlag.fieldPolicy | SceneFlag.fieldReadonly | SceneFlag.fieldEditable
        | SceneFlag.fieldInput | SceneFlag.fieldChange
      for row in revision.nodes {
        let before = snapshot.node(row.node)
        if row.children_count > 0 {
          let next = children.dropFirst(Int(row.children_offset)).prefix(Int(row.children_count))
          let reordered = row.children_count > 1 && !snapshot.children(row.node).elementsEqual(next)
          if reordered { reorderedParents.append(row.node) }
          if reordered || row.children_count == 1 {
            // A retained subtree can inherit a different pixel origin or hidden ancestor.
            for child in next
            where snapshot.parent(child) != Int64(row.node) && snapshot.node(child) != nil {
              resnapRoots.append(child)
              if snapshot.hasHiddenRoots { accessibilityRoots.append(child) }
            }
          }
          if before?.generation != row.generation { movedParents.insert(row.node) }
          if let before, before.x != row.x || before.y != row.y {
            if grid.changesAlignment(from: before, to: row) {
              resnapRoots.append(row.node)
            } else if views[row.node] == nil {
              // A mounted parent carries its children by whole pixels.
              movedParents.insert(row.node)
            }
          }
        }
        guard let before else { continue }
        if before.generation != row.generation { transitions.placing(self, snapshot, row.node) }
        let changed = before.flags ^ row.flags
        if changed & SceneFlag.authoredInert != 0 { inertRoots.append(row.node) }
        if changed & focusFlags != 0
          || ((before.width > 0 && before.height > 0) != (row.width > 0 && row.height > 0)
            && sequentialKeyView(row.node, kind: row.kind)?.acceptsFirstResponder == true)
        {
          focusTopologyChanged = true
        }
      }
    }
    restoreMacCovers(self, snapshot, revision, &inertRoots)
    restoreMacScaleVisibility(self, snapshot, revision)
    accessibilityRoots += try snapshot.apply(revision)
    fades.retire(self, snapshot, removed, whole) { appRowRecycleContainsOld(recyclePlan, $0) }
    let changedRoots = routeRoots.update(self, snapshot, revision)
    refreshShownAuthority(session!, snapshot)
    if macosHasDialogs {
      syncAppDialogs(self, snapshot)
    }

    if let session, macosHasTestIdentifiers {
      collectTestIdentifiers(session, &identifierCursor, &testIdSlots, &testIds)
    }

    var dirtyParentViews: [ObjectIdentifier: NSView] = [:]
    revisitAppScrollOrder(self, &dirtyParentViews)
    let detachedRecycled = detachAppRecycledViews(self, recyclePlan)
    if whole {
      for id in views.keys where snapshot.node(id) == nil {
        if hoveredNode == id { hoveredNode = nil }
        if fieldFocus?.node == id { fieldFocus = nil }
        retireAppBoxShadow(self, id)
        retireView(id)
      }
    } else {
      for id in removed {
        if hoveredNode == id { hoveredNode = nil }
        if fieldFocus?.node == id { fieldFocus = nil }
        retireAppBoxShadow(self, id)
        retireView(id)
      }
    }
    adoptAppRecycledViews(self, detachedRecycled)

    let updates: [UInt32]
    let touched: Set<UInt32>
    if whole {
      touched = []
      updates = snapshot.all
    } else {
      var set = Set(revision.nodes.map(\.node))
      set.formUnion(changedRoots)
      set.formUnion(revision.presented)
      set.formUnion(revision.raising)
      // Side-table removals (e.g. a field's `Text` row clearing to `""`, or `Paint`/`TextColour`/
      // `TextStyle`/`ClipRect`/`Effect` being removed) must reconfigure the owning node (`B4`).
      for r in revision.removals
      where r.table != SceneTable.node.rawValue && r.table != SceneTable.entry.rawValue {
        set.insert(UInt32(truncatingIfNeeded: r.key))
      }
      addGlyphTextTouched(&set, revision)
      addVectorTouched(&set, revision, snapshot)
      includeMacOwners(&set, &placementSet, parent: snapshot.parent, node: snapshot.node)
      // `O(changed)` incremental touched list — never scan `snapshot.all` (`LLP 1253.000` D1).
      // Inert is published on the ancestor, even when only its children have native views.
      if !inertRoots.isEmpty {
        set.formUnion(snapshot.subtree(inertRoots))
        focusTopologyChanged = true
      }
      if !accessibilityRoots.isEmpty {
        set.formUnion(snapshot.subtree(accessibilityRoots))
      }
      touched = set
      updates = Array(set)
      // Even unchanged frames depend on the absolute pixel grid. A fractional
      // move can change a local edge at any depth below a mounted view.
      if newScale {
        placementSet.formUnion(views.keys)
      } else if !resnapRoots.isEmpty {
        placementSet.formUnion(snapshot.subtree(resnapRoots))
      }
      placementSet.formUnion(set)
    }

    // A layout-only node can own keydown without mounting an AppKit view.
    syncMacKeyListeners(self, snapshot, revision, touched, removed, !reorderedParents.isEmpty)
    var newlyMountedIds: [UInt32] = []

    var fonts = MacUpdateFonts()
    for id in updates {
      guard let node = snapshot.node(id) else { continue }
      let projected = node.kind == SceneKind.field.rawValue && isAppToolbarChromeNode(snapshot, id)
      let tier =
        projected ? SceneTier.nothing : (routeRoots.contains(id) ? .view : snapshot.tier(node))
      if tier == .nothing {
        if let old = views[id] {
          if !whole { movedParents.insert(id) }
          retireAppBoxShadow(self, id)
          if let oldParent = old.superview {
            dirtyParentViews[ObjectIdentifier(oldParent)] = oldParent
          }
          retireView(id)
          focusTopologyChanged = true
        }
        continue
      }
      let previous = views[id]
      let checkGlass =
        !whole && macosHasMaterial && previous is SceneBoxView && !movedParents.contains(id)
      let glass = checkGlass ? previous.flatMap(macGlassContent) : nil
      let prevZ = previous?.layer?.zPosition ?? 0
      let view = ensureView(for: id, node: node, focusChanged: &focusTopologyChanged)
      if previous == nil { newlyMountedIds.append(id) }
      try configureView(view, id: id, node: node, snapshot: snapshot, fonts: &fonts)
      if !whole && (previous !== view || (checkGlass && glass !== macGlassContent(view))) {
        movedParents.insert(id)
      }
      syncMacFocusRing(view, node.flags)
      applyMacTitle(view, snapshot, id)
      applyMacPointerTarget(view, snapshot, id)
      let nextZ = view.layer?.zPosition ?? 0
      if prevZ != nextZ, let parent = view.superview {
        dirtyParentViews[ObjectIdentifier(parent)] = parent
      }
    }

    // A paint change can add or remove a parent view. Follow layout-only
    // boxes to the first mounted descendants after configuring their parents.
    var parents = Array(movedParents)
    while let id = parents.popLast() {
      for child in snapshot.children(id) {
        placementSet.insert(child)
        if views[child] == nil && movedParents.insert(child).inserted { parents.append(child) }
      }
    }
    let placementIds = whole ? updates : Array(placementSet)

    // Mount and frame strictly `placementIds` (`O(changed)` on incremental revisions; `LLP 1253.000` D1).
    var placedCount = 0
    for id in placementIds {
      guard let view = views[id], snapshot.node(id) != nil else { continue }
      placedCount += 1
      if macosHasDialogs && isExternallyHostedAppDialog(self, id) {
        updateAppScrollExtent(view, snapshot.scrollExtent(id))
        continue
      }
      let (targetParent, frame, absOrigin) = placement(id, in: snapshot)
      let snapped = grid.snapRect(frame, origin: absOrigin)
      if !whole { transitions.placing(self, snapshot, id) }
      var attachedOrMoved = false
      var placedBeforeAttachment = false
      if view.superview !== targetParent {
        if let oldParent = view.superview {
          dirtyParentViews[ObjectIdentifier(oldParent)] = oldParent
        }
        placedBeforeAttachment = placeNewMacNativeView(view, snapped, id, snapshot)
        targetParent.addSubview(view)
        dirtyParentViews[ObjectIdentifier(targetParent)] = targetParent
        focusTopologyChanged = true
        attachedOrMoved = true
      }
      updateAppScrollExtent(view, snapshot.scrollExtent(id), paneSize: snapped.size) {
        if !placedBeforeAttachment && placeMacView(view, snapped, id, snapshot) {
          attachedOrMoved = true
        }
      }
      if let box = view as? SceneBoxView, attachedOrMoved || whole || touched.contains(id) {
        applyAppBoxShadow(box, id, snapshot, self)
      }
    }
    placementScale = grid.scale
    applyMacGroupedLines(self, snapshot, placementIds, grid)
    applyMacSectionHeaders(
      self, snapshot, placementIds, grid, changed: whole || newScale ? nil : touched)
    lastApplyPlacementCount = placedCount

    // Keyed siblings can trade places without changing their frames, superview or z-index.
    for id in reorderedParents {
      let parent =
        views[id].map { macScrollDocumentContainer($0) ?? macGlassContent($0) ?? $0 }
        ?? placement(id, in: snapshot).0
      dirtyParentViews[ObjectIdentifier(parent)] = parent
      focusTopologyChanged = true
    }

    // Preserve z-order / document sibling order: whole revisions reorder all parents; incremental
    // revisions reorder strictly `dirtyParentViews` (`LLP 1253.000` D1).
    if whole {
      lastApplyReorderParentCount = reorderSubviews(in: snapshot, onlyParents: nil)
    } else {
      lastApplyReorderParentCount = reorderSubviews(in: snapshot, onlyParents: dirtyParentViews)
    }
    if macosHasRouter {
      syncEntryVisibility(in: snapshot)
    }
    transitions.apply(self, snapshot)
    fades.apply(self, snapshot, updates)
    syncAppMenuCommands(
      self, snapshot, revision, whole: whole, changed: touched, removed: removed,
      reordered: !reorderedParents.isEmpty)
    if macosHasNavChrome {
      syncAppToolbarChrome(
        self, snapshot, revision, whole: whole, changed: touched, removed: removed,
        reordered: !reorderedParents.isEmpty)
    }
    if macosHasSceneAdmission {
      applyAppColourScopes(
        self, snapshot, revision, whole: whole, changed: touched, removed: removed)
      syncAppCaretRevision(self, revision, focusTopologyChanged || !reorderedParents.isEmpty)
    }
    syncMacTabs(self, snapshot, placementIds)
    syncMacWorkspace(self, snapshot, whole, touched, removed, revision)
    drainMacWorldCommands(self)

    // Honor `autofocus` (`SceneFlag.autofocus`, `LLP 1258.001` D3) on freshly mounted eligible
    // nodes without stealing focus from an already-focused descendant on later revisions.
    for id in newlyMountedIds {
      guard let node = snapshot.node(id),
        (node.flags & SceneFlag.autofocus) != 0,
        (node.flags & SceneFlag.disabled) == 0,
        !snapshot.inert(id)
      else { continue }
      focusMacNodeById(id, notifyEngine: true)
      break
    }

    if focusTopologyChanged {
      keyViewLoopDirty = true
      if isWindowKey { restoreRootResponder() }
    }

    if macosHasSceneAdmission || macosHasNavChrome {
      let title = snapshotDocumentTitle(self, snapshot)
      if !title.isEmpty, let window, window.title != title {
        window.title = title
      }
    }
  }

  private func retireView(_ id: UInt32) {
    MacImageResults.reset(self, id: id)
    guard let view = views.removeValue(forKey: id) else { return }
    retireMacNativeView(view)
    retireMacVideo(view)
    if macosHasMaterial, let box = view as? SceneBoxView {
      removeAppMaterialFromBox(box, savingFor: self)
    }
    view.removeFromSuperview()
  }

  private func ensureView(
    for id: UInt32, node: ExactSceneNode, focusChanged: inout Bool
  ) -> NSView {
    if isImageSceneKind(node.kind) {
      if let existing = views[id], isMacImageView(existing) { return existing }
      retireView(id)
      let created = makeMacImageView(id)
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    }
    if isSvgSceneKind(node.kind) {
      if let existing = views[id], isMacVectorView(existing) { return existing }
      retireView(id)
      let created = makeMacVectorView(id)
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    }
    if let surface = macReaderView(node.kind, views[id]) ?? macNativeView(node.kind, views[id]) {
      if views[id] !== surface {
        retireView(id)
        views[id] = surface
        createdViewCount += 1
        focusChanged = true
      }
      return surface
    }
    if isVideoSceneKind(node.kind) {
      if let existing = views[id], isMacVideoView(existing) { return existing }
      retireView(id)
      let created = makeMacVideoView(id)
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    }
    if isWorldSceneKind(node.kind) {
      if let existing = views[id], isMacWorldView(existing) { return existing }
      retireView(id)
      let created = makeMacWorldView()
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    }
    if isFormControlSceneKind(node.kind) {
      if let existing = views[id], matchesMacFormControlView(existing, kind: node.kind) {
        return existing
      }
      retireView(id)
      let created = makeMacFormControlView(id, kind: node.kind, host: self)
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    }
    let kind = SceneKind(rawValue: node.kind) ?? .box
    let wantedType: NSView.Type
    switch kind {
    case .text:
      let isInteractiveText = (node.flags & SceneFlag.pressable) != 0
      if isInteractiveText {
        if let existing = views[id], existing is SceneLinkTextView { return existing }
        retireView(id)
        let created = SceneLinkTextView(nodeId: id, frame: .zero)
        views[id] = created
        createdViewCount += 1
        focusChanged = true
        return created
      }
      let wantGlyph = snapshot.map { hasGlyphLinesRow($0, id) } ?? false
      if let existing = views[id] {
        if wantGlyph && isMacGlyphTextView(existing) { return existing }
        if !wantGlyph && existing is SceneTextView { return existing }
      }
      retireView(id)
      let created = wantGlyph ? makeMacGlyphTextView() : SceneTextView(frame: .zero)
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    case .field:
      let multiline = (node.flags & SceneFlag.fieldMultiline) != 0
      let hints = multiline ? nil : snapshot.flatMap { snapshotFieldHints($0, id) }
      if let existing = views[id],
        matchesMacFieldView(existing, multiline: multiline, hints: hints)
      {
        return existing
      }
      retireView(id)
      let (field, reused) = makeMacFieldView(id, multiline: multiline, hints: hints, host: self)
      views[id] = field
      if reused { recycledViewCount += 1 } else { createdViewCount += 1 }
      focusChanged = true
      return field
    case .scroll:
      if let existing = views[id], isMacScrollView(existing) { return existing }
      retireView(id)
      let created = makeMacScrollView(id, host: self)
      views[id] = created
      createdViewCount += 1
      focusChanged = true
      return created
    case .progress:
      wantedType = SceneProgressView.self
    case .pressable, .button:
      wantedType = AppSceneControl.self
    default:
      wantedType =
        (node.flags & SceneFlag.pressable != 0) ? AppSceneControl.self : SceneBoxView.self
    }

    if let existing = views[id], type(of: existing) == wantedType {
      return existing
    }
    retireView(id)
    let created: NSView
    switch kind {
    case .text:
      created = SceneTextView(frame: .zero)
    case .field:
      created = SceneBoxView(nodeId: id, frame: .zero)
    case .scroll:
      created = makeMacScrollView(id, host: self)
    case .progress:
      created = SceneProgressView(nodeId: id, frame: .zero)
    case .pressable, .button:
      created = AppSceneControl(nodeId: id, frame: .zero)
    default:
      created =
        (node.flags & SceneFlag.pressable != 0)
        ? AppSceneControl(nodeId: id, frame: .zero)
        : SceneBoxView(nodeId: id, frame: .zero)
    }
    views[id] = created
    createdViewCount += 1
    focusChanged = true
    return created
  }

  private struct ButtonCaption {
    var owner: UInt32
    var title = ""
    var symbol: UInt32?
    var leading = false
  }

  private func buttonCaption(_ id: UInt32, in snapshot: Snapshot) -> ButtonCaption? {
    let children = snapshot.children(id)
    for child in children {
      if let cn = snapshot.node(child), cn.width > 0.5 && cn.height > 0.5,
        snapshot.tier(cn) != .nothing
      {
        return nil
      }
    }
    // Match layout. The first nonempty text sets the title style, even with a leading symbol.
    var caption = ButtonCaption(owner: id)
    for child in snapshot.subtree(children) {
      guard let kind = snapshot.node(child)?.kind else { continue }
      if isImageSceneKind(kind) {
        caption.symbol = child
        caption.leading = caption.title.isEmpty
      } else if kind == SceneKind.text.rawValue {
        let text = captionText(snapshot.text(child))
        guard !text.isEmpty else { continue }
        if caption.title.isEmpty {
          caption.owner = child
          caption.title = text
        } else {
          caption.title += " " + text
        }
      }
    }
    return caption
  }

  private func captionText(_ text: String) -> String {
    let scalars = text.unicodeScalars
    guard
      scalars.first?.properties.isWhitespace == true
        || scalars.last?.properties.isWhitespace == true
    else { return text }
    guard let first = scalars.firstIndex(where: { !$0.properties.isWhitespace }),
      let last = scalars.lastIndex(where: { !$0.properties.isWhitespace })
    else { return "" }
    return String(scalars[first...last])
  }

  private func configureView(
    _ view: NSView, id: UInt32, node: ExactSceneNode, snapshot: Snapshot,
    fonts: inout MacUpdateFonts
  ) throws {
    let disabled = (node.flags & SceneFlag.disabled) != 0
    let inert = snapshot.inert(id)
    // AppKit can draw a button bezel beyond a zero-size projected header.
    if inert, !view.isHidden, macHeaderCovered(snapshot, id) {
      view.isHidden = true
    }
    let axHidden = inert || snapshot.hiddenByAuthor(id)
    let pressable = (node.flags & SceneFlag.pressable) != 0
    let focusable = (node.flags & SceneFlag.focusable) != 0

    var opacity: CGFloat = 1
    var pointerNone = false
    if macosHasVisualEffects, let effect = snapshotEffectRow(snapshot, id) {
      opacity = CGFloat(effect.opacity)
      pointerNone = effect.interactive == 0
    }
    if view.alphaValue != opacity { view.alphaValue = opacity }

    // Apply z-index (`PaintOrder.rank`) onto every materialized view layer (`apps/apple-appearance`).
    if MacHeaderFace.pins(node) {
      view.layer?.zPosition = CGFloat(UInt32.max) + 1
    } else if let po: ExactScenePaintOrder = snapshot.row(id, .paintorder) {
      let z = CGFloat(po.rank)
      if view.layer?.zPosition != z { view.layer?.zPosition = z }
    } else if view.layer?.zPosition != 0 {
      view.layer?.zPosition = 0
    }

    if configureMacGlyphTextView(view, id, snapshot, self, testIds[id]) {
      return
    }

    if configureMacImageView(view, id, node, snapshot, self, testIds[id]) {
      return
    }

    if configureMacVectorView(view, id, snapshot, self, testIds[id]) {
      return
    }

    if try configureMacNativeView(view, self, node, disabled || inert || pointerNone) {
      return
    }

    if configureMacReader(view, id, node, snapshot, self, testIds[id]) {
      return
    }

    if configureMacVideoView(view, id, snapshot, testIds[id]) {
      return
    }

    if configureMacWorldView(view, id, snapshot, self, testIds[id]) {
      return
    }

    if configureMacFieldView(view, id, node, snapshot, self, disabled, inert, testIds[id], &fonts)
      || configureMacFormControlView(view, id, node, snapshot, self, disabled, inert, testIds[id])
    {
      // AppKit exposes the cell of a field or button, but the view of a switch or text area.
      let target = macFocusTargetView(view)
      let cell: NSAccessibilityProtocol? = (target as? NSControl)?.cell
      let element = cell ?? target
      if element.isAccessibilityElement() == axHidden {
        element.setAccessibilityElement(!axHidden)
      }
      return
    }

    if let linkText = view as? SceneLinkTextView {
      let fontSize = CGFloat(snapshot.font(id) ?? Float(NSFont.systemFontSize))
      let ts: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
      let headingRow: ExactSceneHeading? = snapshot.row(id, .heading)
      let weight = ts?.weight ?? headingRow?.weight ?? 0
      let clampInfo =
        ts.map(snapshotTextStyleExtra)
        ?? MacTextStyleExtra(
          clamp: 0, overflow: 0, decoration: 0, numeric: 0, spacing: 0, lineHeightSet: 0,
          lineHeight: 0, slant: 0, whitespace: 0, family: 0)
      let fontSizePt = headingRow.map { CGFloat($0.size) } ?? fontSize
      let font =
        resolveMacCustomFont(
          self, clampInfo.family, fontSizePt, weight, clampInfo.slant, clampInfo.numeric)
        ?? fonts.resolve(
          size: fontSizePt, weight: weight, slant: clampInfo.slant, numeric: clampInfo.numeric,
          family: clampInfo.family)
      let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
      let alignment = macTextAlignment(ts)
      let lh: CGFloat? = clampInfo.lineHeightSet != 0 ? CGFloat(clampInfo.lineHeight) : nil
      let paint: ExactScenePaint? = snapshot.row(id, .paint)
      let effectiveClamp = macWhitespaceIsNowrap(clampInfo.whitespace) ? 1 : Int(clampInfo.clamp)
      let defaultLinkLight: UInt32 = 0x0066_CCFF
      let defaultLinkDark: UInt32 = 0x409C_FFFF
      linkText.textView.axHidden = true
      linkText.textView.configure(
        text: snapshot.text(id), font: font,
        lightInk: ink?.light ?? defaultLinkLight, darkInk: ink?.dark ?? defaultLinkDark,
        hasInk: true, alignment: alignment, decoration: clampInfo.decoration,
        spacing: clampInfo.spacing, lineHeight: lh, clamp: effectiveClamp,
        ellipsis: clampInfo.overflow == 1, whitespace: clampInfo.whitespace, paint: paint)
      linkText.paint = nil
      linkText.hasAuthoredPaint = false
      linkText.pointerEventsNone = pointerNone
      linkText.isDisabled = disabled || inert
      linkText.isPressable = pressable
      linkText.isFocusableNode = focusable || pressable
      linkText.listensHover = (node.flags & SceneFlag.nativeHover) != 0
      linkText.listensKey = (node.flags & SceneFlag.fieldKey) != 0
      if let slop: ExactSceneSlop = snapshot.row(id, .slop) {
        linkText.hitSlop = NSEdgeInsets(
          top: CGFloat(slop.top), left: CGFloat(slop.left),
          bottom: CGFloat(slop.bottom), right: CGFloat(slop.right))
      } else {
        linkText.hitSlop = NSEdgeInsets()
      }
      linkText.applyClip(snapshot.row(id, .cliprect))
      let role = mapAppKitRole(snapshot.role(id), pressable: true).0
      let name = snapshot.name(id).isEmpty ? snapshot.text(id) : snapshot.name(id)
      linkText.syncAccessibility(
        role: role, label: name, identifier: testIds[id] ?? "", enabled: !disabled && !inert,
        hidden: axHidden)
      linkText.onPress = { [weak self] mouse in
        _ = self?.performAccessiblePress(id, mouse: mouse)
      }
      return
    }

    if let textView = view as? SceneTextView {
      textView.backgroundTransition.configure(snapshot, node)
      let ts: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
      let clampInfo =
        ts.map(snapshotTextStyleExtra)
        ?? MacTextStyleExtra(
          clamp: 0, overflow: 0, decoration: 0, numeric: 0, spacing: 0, lineHeightSet: 0,
          lineHeight: 0, slant: 0, whitespace: 0, family: 0)
      let font = fonts.textFont(self, snapshot, id, ts, clampInfo)
      let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
      let alignment = macTextAlignment(ts)
      let lh: CGFloat? = clampInfo.lineHeightSet != 0 ? CGFloat(clampInfo.lineHeight) : nil
      let paint: ExactScenePaint? = snapshot.row(id, .paint)
      let effectiveClamp = macWhitespaceIsNowrap(clampInfo.whitespace) ? 1 : Int(clampInfo.clamp)
      let rawText = snapshot.text(id)
      let runs = rawText.isEmpty ? MacInlineRuns(self, snapshot, id, &fonts) : MacInlineRuns()
      let isInsideLink: Bool = {
        var at = snapshot.parent(id)
        while at >= 0 {
          if snapshot.role(UInt32(at)) == .link { return true }
          at = snapshot.parent(UInt32(at))
        }
        return false
      }()
      let defaultLinkLight: UInt32 = 0x0066_CCFF
      let defaultLinkDark: UInt32 = 0x409C_FFFF
      textView.axHidden = axHidden
      textView.configure(
        text: rawText, font: font,
        lightInk: ink?.light ?? (isInsideLink ? defaultLinkLight : 0),
        darkInk: ink?.dark ?? (isInsideLink ? defaultLinkDark : 0),
        hasInk: ink != nil || isInsideLink,
        alignment: alignment, decoration: clampInfo.decoration, spacing: clampInfo.spacing,
        lineHeight: lh, clamp: effectiveClamp, ellipsis: clampInfo.overflow == 1,
        whitespace: clampInfo.whitespace, paint: paint, runs: runs)
      textView.syncMacIdentifier(testIds[id] ?? "")
      MacParagraph.configure(textView, snapshot, id, !inert && !disabled, pointerNone)
      return
    }

    if configureMacScrollView(view, id, snapshot, self, testIds[id], axHidden) {
      return
    }

    if let box = view as? SceneBoxView {
      NativeGradient.configure(box, snapshot, id)
      box.backgroundTransition.configure(snapshot, node)
      let paint: ExactScenePaint? = snapshot.row(id, .paint)
      box.headerFace = MacHeaderFace()
      box.paint = paint
      box.hasAuthoredPaint = paint != nil
      box.pointerEventsNone = pointerNone
      box.isDisabled = disabled || inert
      box.isPressable = pressable
      box.isFocusableNode = focusable || pressable
      box.listensHover = (node.flags & SceneFlag.nativeHover) != 0
      box.listensKey = (node.flags & SceneFlag.fieldKey) != 0
      box.listensContextMenu = appContextTarget(snapshot, node)
      // When an authored control is disabled and sets no explicit opacity row, dim slightly to
      // match macOS native disabled affordance (`B11`).
      if disabled && opacity == 1 && (pressable || node.kind == SceneKind.button.rawValue) {
        view.alphaValue = 0.45
      }
      if let slop: ExactSceneSlop = snapshot.row(id, .slop) {
        box.hitSlop = NSEdgeInsets(
          top: CGFloat(slop.top), left: CGFloat(slop.left),
          bottom: CGFloat(slop.bottom), right: CGFloat(slop.right))
      } else {
        box.hitSlop = NSEdgeInsets()
      }
      box.applyClip(snapshot.row(id, .cliprect))
      box.needsDisplay = true

      // Hide closed `<dialog>` subtrees until opened by `MacDialogHost`.
      let closed = macosHasDialogs && isClosedAppDialog(self, id, snapshot)
      if closed { box.isHidden = true }
      if macosHasMaterial {
        applyAppMaterialOnBox(box, id, snapshot, self, closed: closed)
      }
      applyAppBoxShadow(box, id, snapshot, self)

      var (role, subrole) = mapAppKitRole(
        snapshot.role(id), pressable: pressable, named: !snapshot.name(id).isEmpty)
      if let progress = box as? SceneProgressView {
        let authored: ExactSceneAuthored? = snapshot.row(id, .authored)
        if let authored, authored.state & macValuedMask != 0 {
          progress.configureProgress(Double(authored.value) / 1_000_000)
          role = .progressIndicator
        } else {
          progress.configureProgress(nil)
          role = .busyIndicator
        }
        subrole = nil
      }
      let caption = node.kind == SceneKind.button.rawValue ? buttonCaption(id, in: snapshot) : nil
      let label: String
      if let caption, (snapshot.row(id, .label) as ExactSceneLabel?) == nil {
        label = caption.title
      } else {
        label = snapshot.name(id)
      }
      box.syncAccessibility(
        role: role, subrole: subrole, label: label, identifier: testIds[id] ?? "",
        enabled: !disabled && !inert, hidden: axHidden)

      if let control = box as? SceneControlView {
        bindDragLink(control, node, snapshot)
        bindSpringLink(control, node, snapshot)
        syncMacChoice(control, snapshot)
        control.onPress = { [weak self] mouse in
          _ = self?.performAccessiblePress(id, mouse: mouse)
        }
        if let caption {
          let owner = caption.owner
          let size = CGFloat(snapshot.font(owner) ?? Float(NSFont.systemFontSize))
          let ts: ExactSceneTextStyle? = snapshot.row(owner, .textstyle)
          let ink: ExactSceneTextColour? = snapshot.row(owner, .textcolour)
          let font = fonts.resolve(
            size: size, weight: ts?.weight ?? 0, slant: 0, numeric: 0, family: 0)
          let hasBackdrop =
            macosHasMaterial && control.subviews.first.map(isAppBackdropSubview) == true
          let face = control.applyNativeButton(
            title: caption.title, font: font, ink: ink, drawBezel: paint == nil && !hasBackdrop)
          configureMacButtonSymbol(face, caption.symbol, leading: caption.leading, snapshot, self)
        } else {
          control.clearNativeButton()
        }
      }
    }
  }

  func placement(_ id: UInt32, in snapshot: Snapshot) -> (NSView, CGRect, CGPoint) {
    guard let node = snapshot.node(id) else { return (self, .zero, .zero) }
    var frame = node.frame
    let sheets = routeOwners.hasMounts
    if sheets, let pane = routeOwners.pane(id, node.generation) {
      frame.origin = routeOwners.localOrigin(id, node.generation, frame.origin)
      return (pane, frame, frame.origin)
    }
    var absOrigin = CGPoint(x: frame.minX, y: frame.minY)
    var at = snapshot.parent(id)
    var parent: NSView?
    while at >= 0 {
      let pid = UInt32(at)
      if parent == nil, let pv = views[pid] {
        parent = macScrollDocumentContainer(pv) ?? macGlassContent(pv) ?? pv
      } else if parent == nil, let pn = snapshot.node(pid) {
        frame.origin.x += CGFloat(pn.x)
        frame.origin.y += CGFloat(pn.y)
      }
      if let pn = snapshot.node(pid) {
        // The sheet's own reserved edges participate in pixel snapping.
        if sheets, routeOwners.pane(pid, pn.generation) != nil {
          let local = routeOwners.localOrigin(pid, pn.generation, pn.frame.origin)
          absOrigin.x += local.x
          absOrigin.y += local.y
          break
        }
        absOrigin.x += CGFloat(pn.x)
        absOrigin.y += CGFloat(pn.y)
      }
      at = snapshot.parent(pid)
    }
    return (parent ?? self, frame, absOrigin)
  }

  @discardableResult
  private func reorderSubviews(
    in snapshot: Snapshot, onlyParents: [ObjectIdentifier: NSView]?
  ) -> Int {
    var byParent: [ObjectIdentifier: (NSView, [(UInt32, NSView)])] = [:]
    if let onlyParents {
      byParent = onlyParents.compactMapValues { parent in
        let ordered = orderedDirectChildren(of: parent, in: snapshot)
        return ordered.isEmpty ? nil : (parent, ordered)
      }
    } else {
      for id in snapshot.all {
        guard let view = views[id], let parent = view.superview else { continue }
        byParent[ObjectIdentifier(parent), default: (parent, [])].1.append((id, view))
      }
    }
    var reordered = 0
    // Reorder in place via `sortSubviews` instead of `parent.subviews = desired` so AppKit never
    // resigns `firstResponder` on an active text field during sibling reorder (`Exact2 Trap 23`).
    // Keep non-scene backdrop views (such as `MacMaterialView`) behind all scene children, place
    // each node's outer `box-shadow` carriers immediately behind that node, and sort scene
    // siblings stably by `(zPosition, documentOrder)` so AppKit visual compositing,
    // `cacheDisplay` snapshots, and `hitTest` honor CSS `z-index` (`Wave 4a B1`, `Wave 4b B3`).
    for (_, (parent, rawDesired)) in byParent {
      let orderedNodes: [(UInt32, NSView)]
      if rawDesired.count > 1 && rawDesired.contains(where: { ($0.1.layer?.zPosition ?? 0) != 0 }) {
        orderedNodes = rawDesired.enumerated().sorted { a, b in
          let za = a.element.1.layer?.zPosition ?? 0
          let zb = b.element.1.layer?.zPosition ?? 0
          return za == zb ? a.offset < b.offset : za < zb
        }.map(\.element)
      } else {
        orderedNodes = rawDesired
      }
      var desired: [NSView] = []
      desired.reserveCapacity(orderedNodes.count)
      for (nid, v) in orderedNodes {
        for carrier in appOuterShadowCarriers(self, nid) where carrier.superview === parent {
          desired.append(carrier)
        }
        desired.append(v)
      }
      let existingBackdrop = parent.subviews.filter { isAppBackdropSubview($0) }
      let fullDesired = existingBackdrop + desired
      if parent.subviews.elementsEqual(fullDesired, by: ===) { continue }
      if deferAppScrollOrder(parent, fullDesired) { continue }
      reordered += 1
      Self.sortMacSubviews(parent, fullDesired)
    }
    return reordered
  }

  static func sortMacSubviews(_ parent: NSView, _ fullDesired: [NSView]) {
    var rank: [ObjectIdentifier: Int] = [:]
    rank.reserveCapacity(fullDesired.count)
    for (i, v) in fullDesired.enumerated() { rank[ObjectIdentifier(v)] = i }
    final class RankBox {
      let rank: [ObjectIdentifier: Int]
      init(_ r: [ObjectIdentifier: Int]) { rank = r }
    }
    let box = RankBox(rank)
    let ctx = Unmanaged.passUnretained(box).toOpaque()
    parent.sortSubviews(
      { a, b, raw in
        guard let raw else { return .orderedSame }
        let table = Unmanaged<RankBox>.fromOpaque(raw).takeUnretainedValue().rank
        let ra = table[ObjectIdentifier(a)] ?? Int.max
        let rb = table[ObjectIdentifier(b)] ?? Int.max
        if ra < rb { return .orderedAscending }
        if ra > rb { return .orderedDescending }
        return .orderedSame
      }, context: ctx)
  }

  /// Collect direct mounted scene children of `parent` in deterministic document preorder
  /// without walking `snapshot.all` (`LLP 1253.000` D1).
  private func orderedDirectChildren(of parent: NSView, in snapshot: Snapshot) -> [(UInt32, NSView)]
  {
    if let owner = (parent as? SceneBoxView)?.nodeId ?? macScrollDocumentNode(parent)
      ?? macGlassOwner(parent)
    {
      var out: [(UInt32, NSView)] = []
      func collect(_ pid: UInt32) {
        for cid in snapshot.children(pid) {
          if let v = views[cid], v.superview === parent {
            out.append((cid, v))
          } else if views[cid] == nil {
            collect(cid)
          }
        }
      }
      collect(owner)
      return out
    }
    return snapshot.all.compactMap { id in
      guard let v = views[id], v.superview === parent else { return nil }
      return (id, v)
    }
  }

  func refreshAllAppearances() {
    refreshAppearances(in: views.keys)
    syncAppCaret(self)
  }

  func refreshAppearances<IDs: Sequence>(in ids: IDs) where IDs.Element == UInt32 {
    guard let snapshot else { return }
    let ap = window?.appearance ?? appearance
    var fonts = MacUpdateFonts()
    func refresh(_ view: NSView, _ node: ExactSceneNode) {
      do {
        try configureView(view, id: node.node, node: node, snapshot: snapshot, fonts: &fonts)
      } catch {
        presentRefusal(String(describing: error))
      }
    }
    for id in ids {
      guard let view = views[id] else { continue }
      if let linkText = view as? SceneLinkTextView, let node = snapshot.node(id) {
        refresh(linkText, node)
        linkText.textView.needsDisplay = true
        linkText.needsDisplay = true
      } else if let box = view as? SceneBoxView {
        box.needsDisplay = true
        applyAppBoxShadow(box, id, snapshot, self)
        refreshAppMaterialAppearance(box, ap)
      } else if let textView = view as? SceneTextView {
        if textView.label?.runs.joined != nil, let node = snapshot.node(id) {
          refresh(view, node)
          textView.needsDisplay = true
          continue
        }
        let row: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
        let style = row.map(snapshotTextStyleExtra)
        let font = fonts.textFont(self, snapshot, id, row, style)
        textView.refreshAppearance(
          font: font, decoration: style?.decoration ?? 0, spacing: style?.spacing ?? 0)
      } else if let node = snapshot.node(id) {
        refresh(view, node)
        view.needsDisplay = true
      }
    }
  }
}

func macTextAlignment(_ style: ExactSceneTextStyle?) -> NSTextAlignment {
  guard let raw = style?.alignment, raw != 0 else { return .natural }
  return textAlignment(raw - 1)
}

/// The AX API mapping of https://www.w3.org/TR/core-aam-1.2/; an unnamed region is no landmark.
private func mapAppKitRole(_ role: SceneRole, pressable: Bool, named: Bool = true) -> MacAXRole {
  switch role {
  case .button: return (.button, nil)
  case .heading, .text: return (.staticText, nil)
  case .textbox: return (.textField, nil)
  case .searchbox: return (.textField, .searchField)
  case .list, .listbox: return (.list, nil)
  case .listitem, .row: return (.row, nil)
  case .treeitem: return (.row, .outlineRow)
  case .tree: return (.outline, nil)
  case .table, .grid: return (.table, nil)
  case .cell, .gridcell, .columnheader, .rowheader: return (.cell, nil)
  case .checkbox: return (.checkBox, nil)
  case .radio: return (.radioButton, nil)
  case .link: return (.link, nil)
  case .slider: return (.slider, nil)
  case .meter: return (.levelIndicator, NSAccessibility.Subrole(rawValue: "AXMeter"))
  case .toolbar: return (.toolbar, nil)
  case .region where named: return (.group, .init(rawValue: "AXLandmarkRegion"))
  default:
    if let subrole = groupSubroles[role] { return (.group, .init(rawValue: subrole)) }
    return (pressable && ![.region, .group, .dialog].contains(role) ? .button : .group, nil)
  }
}

typealias MacAXRole = (NSAccessibility.Role, NSAccessibility.Subrole?)
private let groupSubroles: [SceneRole: String] = [
  .main: "AXLandmarkMain", .navigation: "AXLandmarkNavigation",
  .complementary: "AXLandmarkComplementary", .search: "AXLandmarkSearch",
  .article: "AXDocumentArticle", .note: "AXDocumentNote", .tooltip: "AXUserInterfaceTooltip",
  .application: "AXWebApplication", .code: "AXCodeStyleGroup",
]

// Keep only the first few system faces for this update. Custom faces belong to the window.
struct MacUpdateFonts {
  private struct Face {
    let size: CGFloat
    let weight, slant, numeric, family: UInt32
    let font: NSFont
  }

  private var faces: [Face] = []

  @MainActor mutating func textFont(
    _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32,
    _ row: ExactSceneTextStyle?, _ style: MacTextStyleExtra?
  ) -> NSFont {
    let heading: ExactSceneHeading? = snapshot.row(id, .heading)
    let size = CGFloat(heading?.size ?? snapshot.font(id) ?? Float(NSFont.systemFontSize))
    let weight = row?.weight ?? heading?.weight ?? 0
    let family = style?.family ?? 0
    let slant = style?.slant ?? 0
    let numeric = style?.numeric ?? 0
    return resolveMacCustomFont(host, family, size, weight, slant, numeric)
      ?? resolve(size: size, weight: weight, slant: slant, numeric: numeric, family: family)
  }

  mutating func resolve(
    size: CGFloat, weight: UInt32, slant: UInt32, numeric: UInt32, family: UInt32 = 0,
    using lookup: (CGFloat, UInt32, UInt32, UInt32, UInt32) -> NSFont = resolveMacFont
  ) -> NSFont {
    for face in faces
    where face.size == size && face.weight == weight
      && face.family == family && face.numeric == numeric && face.slant == slant
    {
      return face.font
    }
    let font = lookup(size, weight, slant, numeric, family)
    if faces.count < 8 {
      faces.append(
        Face(size: size, weight: weight, slant: slant, numeric: numeric, family: family, font: font)
      )
    }
    return font
  }
}
