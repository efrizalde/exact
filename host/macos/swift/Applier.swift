import AppKit
import QuartzCore

extension Snapshot {
  func displayNone(_ id: UInt32) -> Bool {
    let authored: ExactSceneAuthored? = row(id, .authored)
    return (authored?.state ?? 0) & macDisplayNoneMask != 0
  }
}

/// Cumulative device-pixel edge snapping (1/64 pt layout units snapped half-up to backing scale)
/// so adjacent boxes never hairline-gap on Retina or 1x displays (`LLP 1252` D1/D4).
struct PixelGrid {
  let scale: CGFloat
  func snap(_ value: CGFloat) -> CGFloat {
    scale > 0 ? floor(value * scale + 0.5) / scale : value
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

typealias MacPlacement = (parent: NSView, frame: CGRect, origin: CGPoint, grid: PixelGrid)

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
      // Each path needs only its nearest native button but every enclosing scroll and select.
      // A sibling can reach this ancestor without passing through the same button.
      if shared,
        foundButton ? !aboveButton.insert(aid).inserted : !seekingButton.insert(aid).inserted
      {
        break
      }
      if let pn = node(aid) {
        if MacInlineRuns.enabled && pn.kind == SceneKind.text.rawValue { set.insert(aid) }
        // An option can change its title or availability without changing the select's value.
        if isFormControlSceneKind(pn.kind) && pn.kind == SceneKind.select.rawValue {
          set.insert(aid)
        }
        // Custom buttons and links can take their accessible name from descendant text.
        if pn.kind == SceneKind.pressable.rawValue { set.insert(aid) }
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

// Matched rows keep their hierarchy. Only detached leaves reach these stacks.
@MainActor struct MacRetiredViews {
  private static let limit = 128
  private static let defaultBorder = CALayer().borderColor
  fileprivate var boxes: [SceneBoxView] = []
  fileprivate var labels: [SceneTextView] = []
  fileprivate var glyphs: [NSView] = []

  var isEmpty: Bool { boxes.isEmpty && labels.isEmpty && glyphs.isEmpty }

  mutating func save(_ view: NSView) {
    func prepare() -> Bool {
      guard view.superview == nil, view.subviews.isEmpty, view.constraints.isEmpty,
        view.gestureRecognizers.isEmpty, view.menu == nil,
        !view.isRotatedOrScaledFromBase, view.nextKeyView == nil, let layer = view.layer
      else { return false }
      // AppKit installs a tracking area for a tooltip. Anything left has another owner.
      if view.toolTip != nil {
        view.toolTip = nil
        view.setAccessibilityHelp(nil)
      }
      guard view.trackingAreas.isEmpty else { return false }
      if view.focusRingType != .default { view.focusRingType = .default }
      if view.isAccessibilityHidden() { view.setAccessibilityHidden(false) }
      if view.alphaValue != 1 { view.alphaValue = 1 }
      if view.isHidden { view.isHidden = false }
      if view.bounds.origin != .zero { view.setBoundsOrigin(.zero) }
      view.frame = .zero
      layer.removeAllAnimations()
      if !CATransform3DIsIdentity(layer.transform) { layer.transform = CATransform3DIdentity }
      (layer.contents, layer.backgroundColor, layer.borderWidth, layer.borderColor) = (
        nil, nil, 0, Self.defaultBorder
      )
      (layer.cornerRadius, layer.cornerCurve, layer.opacity, layer.zPosition) = (0, .circular, 1, 0)
      (layer.shadowOpacity, layer.shadowPath, layer.mask, layer.masksToBounds) = (
        0, nil, nil, false
      )
      return true
    }
    if let box = view as? SceneBoxView {
      guard type(of: box) == SceneBoxView.self, boxes.count < Self.limit,
        !box.translatesAutoresizingMaskIntoConstraints, !box.headerFace.pinned,
        !box.isFocusableNode, prepare()
      else { return }
      box.resetForRecycle(newId: 0)
      if box.accessibilityValue() != nil { box.setAccessibilityValue(nil) }
      if box.layer?.sublayers == nil { boxes.append(box) }
    } else if let label = view as? SceneTextView, labels.count < Self.limit, prepare() {
      label.resetForRecycle()
      if label.layer?.sublayers == nil { labels.append(label) }
    } else if isMacGlyphTextView(view), glyphs.count < Self.limit, prepare() {
      resetRecycledMacGlyphText(view, nil, 0)
      if view.layer?.sublayers == nil { glyphs.append(view) }
    }
  }
}

private struct MacRetirePool {
  struct Key: Hashable {
    let slot: UInt8
    let parent: ObjectIdentifier
  }
  private var byParent: [Key: [NSView]] = [:]
  private var bySlot: [[NSView]] = [[], [], []]
  private var all: [NSView] = []
  private var claimed = Set<ObjectIdentifier>()
  var isEmpty: Bool { all.isEmpty }
  mutating func reserve(_ count: Int) {
    all.reserveCapacity(count)
    claimed.reserveCapacity(count)
  }
  mutating func add(_ view: NSView) -> Bool {
    let slot: UInt8
    switch type(of: view) {
    case is SceneBoxView.Type where type(of: view) == SceneBoxView.self: slot = 0
    case is AppSceneControl.Type where type(of: view) == AppSceneControl.self: slot = 1
    case is SceneTextView.Type where type(of: view) == SceneTextView.self: slot = 2
    default: return false
    }
    all.append(view)
    bySlot[Int(slot)].append(view)
    if let parent = view.superview {
      byParent[Key(slot: slot, parent: ObjectIdentifier(parent)), default: []].append(view)
    }
    return true
  }
  mutating func take(_ slot: UInt8, preferredParent: NSView) -> NSView? {
    let key = Key(slot: slot, parent: ObjectIdentifier(preferredParent))
    while let v = byParent[key]?.popLast() {
      if claimed.insert(ObjectIdentifier(v)).inserted { return v }
    }
    byParent.removeValue(forKey: key)
    // Cross-parent reuse takes only leaf views so subview attachment can never form a cycle.
    while let v = bySlot[Int(slot)].popLast() {
      if v.subviews.isEmpty && claimed.insert(ObjectIdentifier(v)).inserted { return v }
    }
    return nil
  }
  func detachUnclaimed(_ detach: (NSView, Bool) -> Void) {
    guard claimed.count < all.count else { return }
    let kept = Set(all.lazy.map(ObjectIdentifier.init)).subtracting(claimed)
    for v in all.reversed() where kept.contains(ObjectIdentifier(v)) {
      detach(v, v.superview.map { !kept.contains(ObjectIdentifier($0)) } ?? false)
    }
  }
}

protocol MacAccessibilityLeaf: AnyObject {
  var axHidden: Bool { get set }
}

extension SessionView {
  var rowRecycleAllowed: Bool {
    !NSWorkspace.shared.isVoiceOverEnabled && !NSWorkspace.shared.isSwitchControlEnabled
  }

  // Only inherited input and accessibility changed. Leave the content and frame alone.
  private func applyInheritedState(
    _ id: UInt32, _ snapshot: Snapshot, inert: Bool, hidden: Bool
  ) -> Bool {
    guard let view = views[id] else { return true }
    guard !macHeaderCovered(snapshot, id) else { return false }
    if let box = view as? SceneBoxView, !macTabContainer(snapshot, id),
      let node = snapshot.node(id)
    {
      // The default glass interaction follows the pressable owner's enabled state.
      if box.isPressable && macHasMaterial(snapshot, id) { return false }
      box.isDisabled = inert || node.flags & SceneFlag.disabled != 0
      box.syncAccessibilityState(enabled: !box.isDisabled, hidden: hidden)
      return true
    }
    if let text = view as? SceneTextView, MacParagraph.reader(text) != nil { return false }
    guard let leaf = view as? MacAccessibilityLeaf else { return false }
    leaf.axHidden = hidden
    return true
  }

  func apply(_ revision: Revision) throws {
    let whole = revision.header.whole != 0
    let removed = revision.removals.compactMap {
      $0.table == SceneTable.node.rawValue ? UInt32(truncatingIfNeeded: $0.key) : nil
    }

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }

    if snapshot == nil { snapshot = Snapshot() }
    guard let snapshot else { return }
    let recyclePlan = prepareMacRowRecycle(snapshot, revision, removed)
    // Send leave while the retiring hover target still belongs to the displayed revision.
    if let hov = hoveredNode, let session, let hNode = snapshot.node(hov),
      (hNode.flags & SceneFlag.nativeHover) != 0,
      (hNode.flags & SceneFlag.disabled) == 0, !snapshot.inert(hov)
    {
      let removedInWhole = whole && !revision.nodes.contains(where: { $0.node == hov })
      if removed.contains(hov) || appRowRecycleContainsOld(recyclePlan, hov) || removedInWhole {
        hoveredNode = nil
        let hTarget = ExactSceneTarget(
          revision: snapshot.header.revision, node: hov, generation: hNode.generation)
        _ = postAppNativeEvent(session, hTarget, 8, "", snapshot)
      }
    }
    var transitions = MacTransitions(self, snapshot, revision)
    var focusTopologyChanged = whole || !removed.isEmpty || macTabRanksChanged(revision)
    var inertRoots = [UInt32]()
    var accessibilityRoots = [UInt32]()
    var reorderedParents = [UInt32]()
    var placementSet = Set<UInt32>()
    var placementOnly = Set<UInt32>()
    var movedParents = Set<UInt32>()
    var changedColumns: [UInt32] = []
    var motion = MacDocumentMotion()
    var extentTriggers = Set<UInt32>()
    var scrollExtentDirty = Set<UInt32>()
    let grid = PixelGrid(scale: textScale)
    let newScale = grid.scale != placementScale
    let hasSurfaces = routeOwners.hasMounts || (macosHasDialogs && appOpenDialogsCount(self) > 0)
    var resnapRoots: [UInt32] = []
    func markScrollAncestors(_ ids: some Sequence<UInt32>) {
      var seen = Set<UInt32>()
      for id in ids {
        var at = snapshot.parent(id)
        while at >= 0, seen.insert(UInt32(at)).inserted {
          let aid = UInt32(at)
          if let pn = snapshot.node(aid),
            pn.kind == SceneKind.scroll.rawValue || (pn.flags & SceneFlag.scrolls) != 0
          {
            scrollExtentDirty.insert(aid)
          }
          at = snapshot.parent(aid)
        }
      }
    }
    func isSubseq<A: Collection, B: Collection>(_ a: A, _ b: B) -> Bool
    where A.Element == UInt32, B.Element == UInt32 {
      var i = a.startIndex
      for x in b where i < a.endIndex && x == a[i] { a.formIndex(after: &i) }
      return i == a.endIndex
    }
    if !whole {
      var preTriggers = removed
      if macosHasScroll {
        for id in removed where views[id].map(isMacScrollView) == true {
          if let column = snapshot.firstChild(id, only: true) { changedColumns.append(column) }
        }
      }
      let children = revision.children
      for r in children.prefix(Int(revision.header.roots)) where snapshot.parent(r) >= 0 {
        preTriggers.append(r)
        resnapRoots.append(r)
      }
      let focusFlags =
        SceneFlag.disabled | SceneFlag.focusable | SceneFlag.pressable
        | SceneFlag.fieldPolicy | SceneFlag.fieldReadonly | SceneFlag.fieldEditable
        | SceneFlag.fieldInput | SceneFlag.fieldChange
      for row in revision.nodes {
        let before = snapshot.node(row.node)
        // A sibling can change the document mount without changing the column's frame.
        if macosHasScroll {
          let old =
            before?.kind == SceneKind.scroll.rawValue
            ? snapshot.firstChild(row.node, only: true) : nil
          let next =
            row.kind == SceneKind.scroll.rawValue && row.children_count == 1
            ? children.dropFirst(Int(row.children_offset)).first : nil
          if old != next {
            if let old { changedColumns.append(old) }
            if let next { changedColumns.append(next) }
          }
          if before.map({
            ($0.x, $0.y, $0.width, $0.height, $0.flags & SceneFlag.scrolls)
              != (row.x, row.y, row.width, row.height, row.flags & SceneFlag.scrolls)
          }) ?? true {
            extentTriggers.insert(row.node)
          }
        }
        var sameChildren = true
        if row.children_count > 0 {
          let next = children.dropFirst(Int(row.children_offset)).prefix(Int(row.children_count))
          let oldKids = snapshot.children(row.node)
          let changedKids = !oldKids.elementsEqual(next)
          sameChildren = !changedKids
          var reparented = false
          if changedKids || row.children_count == 1 {
            for child in next {
              let oldParent = snapshot.parent(child)
              if oldParent != Int64(row.node) && snapshot.node(child) != nil {
                reparented = true
                resnapRoots.append(child)
                extentTriggers.insert(child)
                if oldParent >= 0 { preTriggers.append(child) }
                if snapshot.hasHiddenRoots { accessibilityRoots.append(child) }
              }
            }
          }
          let sameOrder =
            oldKids.count != next.count
            && (oldKids.count < next.count ? isSubseq(oldKids, next) : isSubseq(next, oldKids))
          if row.children_count > 1 && changedKids && (reparented || !sameOrder) {
            reorderedParents.append(row.node)
          }
          if before?.generation != row.generation { movedParents.insert(row.node) }
          if let before, before.x != row.x || before.y != row.y {
            let surface = hasSurfaces ? placement(row.node, in: snapshot).grid : grid
            if surface.changesAlignment(from: before, to: row) {
              resnapRoots.append(row.node)
            } else if views[row.node] == nil {
              movedParents.insert(row.node)
            }
          }
        }
        guard let before else { continue }
        if before.generation != row.generation { transitions.placing(self, snapshot, row.node) }
        if !newScale, sameChildren, before.x != row.x || before.y != row.y,
          (before.generation, before.kind, before.flags, before.width, before.height)
            == (row.generation, row.kind, row.flags, row.width, row.height),
          row.children_count > 0 || snapshot.firstChild(row.node) == nil
        {
          motion.collect(self, snapshot, before, row)
          if row.children_count == 0 { placementOnly.insert(row.node) }
        }
        let changed = before.flags ^ row.flags
        if changed & SceneFlag.authoredInert != 0 { inertRoots.append(row.node) }
        if changed & focusFlags != 0
          || ((before.width > 0 && before.height > 0) != (row.width > 0 && row.height > 0)
            && sequentialKeyView(row.node, kind: row.kind)?.acceptsFirstResponder == true)
        {
          focusTopologyChanged = true
        }
      }
      if !preTriggers.isEmpty { markScrollAncestors(preTriggers) }
    }
    restoreMacCovers(self, snapshot, revision, &inertRoots)
    let positions = ScrollPositionWrites(revision, snapshot)
    accessibilityRoots += try snapshot.apply(revision)
    fades.retire(self, snapshot, removed, whole) { appRowRecycleContainsOld(recyclePlan, $0) }
    let changedRoots = routeRoots.update(self, snapshot, revision)
    refreshShownAuthority(session!, snapshot)
    if macosHasDialogs { syncAppDialogs(self, snapshot, revision) }

    if let session, macosHasTestIdentifiers {
      collectTestIdentifiers(session, &identifierCursor, &testIdSlots, &testIds)
    }

    var dirtyParentViews: [ObjectIdentifier: NSView] = [:]
    func markDirtyParent(_ view: NSView) { dirtyParentViews[ObjectIdentifier(view)] = view }
    scrollReports.revisitOrder(&dirtyParentViews)
    let detachedRecycled = detachMacRecycledViews(recyclePlan)
    let retiring = whole ? views.keys.filter { snapshot.node($0) == nil } : removed
    let recycle = (!retiring.isEmpty || !retiredViews.isEmpty) && rowRecycleAllowed
    if !recycle && !retiredViews.isEmpty { retiredViews = MacRetiredViews() }
    let batchRetire = retiring.count > 1
    let canPool = batchRetire && recycle
    var pool = MacRetirePool()
    var lockedViews = Set<ObjectIdentifier>()
    if canPool {
      pool.reserve(retiring.count)
      var cur = window?.firstResponder as? NSView
      while let v = cur {
        lockedViews.insert(ObjectIdentifier(v))
        cur = v.superview
      }
    }
    var retiringViews = Set<ObjectIdentifier>()
    var toDetach: [NSView] = []
    if batchRetire {
      retiringViews.reserveCapacity(retiring.count)
      toDetach.reserveCapacity(retiring.count)
    }
    for id in retiring.reversed() {
      if hoveredNode == id { hoveredNode = nil }
      if fieldFocus?.node == id { fieldFocus = nil }
      retireAppBoxShadow(self, id)
      guard let view = retireView(id, detach: !batchRetire, recycle: recycle) else { continue }
      if canPool && !lockedViews.contains(ObjectIdentifier(view)) && macGlassContent(view) == nil
        && view.gestureRecognizers.isEmpty && view.menu == nil
        && !(macosHasDialogs && isExternallyHostedAppDialog(self, id))
        && !(type(of: view) == SceneBoxView.self && view.translatesAutoresizingMaskIntoConstraints)
        && pool.add(view)
      {
        continue
      }
      retiringViews.insert(ObjectIdentifier(view))
      if let doc = macScrollDocumentContainer(view) { retiringViews.insert(ObjectIdentifier(doc)) }
      toDetach.append(view)
    }
    for view in toDetach.reversed() {
      let unlink = view.superview.map { !retiringViews.contains(ObjectIdentifier($0)) } ?? false
      detachView(view, recycle: recycle && unlink, unlink: unlink)
    }
    adoptMacRecycledViews(detachedRecycled)

    var dialogsChanged = !whole && appDialogRowsChanged(revision)
    let updates: [UInt32]
    let touched: Set<UInt32>
    if whole {
      touched = []
      updates = snapshot.all
    } else {
      var set = Set(revision.nodes.map(\.node))
      for id in revision.macTransformNodes where !set.contains(id) && snapshot.firstChild(id) == nil
      {
        placementOnly.insert(id)
      }
      if resnapRoots.isEmpty { motion.apply(self, snapshot, &set, hasSurfaces ? nil : grid) }
      set.formUnion(changedRoots)
      for id in changedColumns where snapshot.node(id) != nil { set.insert(id) }
      let presented = revision.presented
      if !placementOnly.isEmpty {
        // A different ancestor can change link ink or accessibility without a label edit.
        if newScale || !resnapRoots.isEmpty || !inertRoots.isEmpty || !accessibilityRoots.isEmpty
          || !removed.isEmpty || !revision.roles.isEmpty
        {
          placementOnly.removeAll()
        } else {
          placementOnly.subtract(presented)
        }
      }
      set.formUnion(presented)
      set.formUnion(revision.raising)
      // Removing a side row restores the owner's defaults.
      for r in revision.removals
      where r.table != SceneTable.node.rawValue && r.table != SceneTable.entry.rawValue {
        let id = UInt32(truncatingIfNeeded: r.key)
        if r.table == SceneTable.authored.rawValue { placementOnly.removeAll() }
        placementOnly.remove(id)
        set.insert(id)
        if r.table == SceneTable.scrollextent.rawValue { scrollExtentDirty.insert(id) }
        if r.table == SceneTable.cliprect.rawValue { extentTriggers.insert(id) }
        if appRemovesDialog(r) { dialogsChanged = true }
      }
      for row in revision.scroll_extents { scrollExtentDirty.insert(row.node) }
      for row in revision.clips { extentTriggers.insert(row.node) }
      if !extentTriggers.isEmpty { markScrollAncestors(extentTriggers) }
      addGlyphTextTouched(&set, revision)
      addVectorTouched(&set, revision, snapshot)
      includeMacOwners(&set, &placementSet, parent: snapshot.parent, node: snapshot.node)
      // Even unchanged frames depend on the absolute pixel grid. A fractional
      // move can change a local edge at any depth below a mounted view.
      if newScale {
        placementSet.formUnion(views.keys)
      } else if !resnapRoots.isEmpty {
        placementSet.formUnion(snapshot.subtree(resnapRoots))
      }
      // Listeners and menus still need every descendant. Reparented or resnapped
      // views and owners of changed rows take the full configuration path.
      if !inertRoots.isEmpty { focusTopologyChanged = true }
      if inertRoots.isEmpty && accessibilityRoots.isEmpty {
        touched = set
      } else {
        let direct = !macosHasRouter && !macosHasNavChrome && !macosHasDialogs
        let hasHidden = snapshot.hasHiddenRoots
        var seen = Set<UInt32>()
        var stack = (inertRoots + accessibilityRoots).map {
          ($0, snapshot.inert($0), hasHidden && snapshot.hiddenByAuthor($0))
        }
        while let (id, upInert, upHidden) = stack.popLast() {
          guard seen.insert(id).inserted else { continue }
          let inert =
            direct
            ? (upInert || ((snapshot.node(id)?.flags ?? 0) & SceneFlag.authoredInert) != 0)
            : snapshot.inert(id)
          let hidden = upHidden || (hasHidden && snapshot.hiddenRoots.contains(id))
          if !set.contains(id)
            && (placementSet.contains(id)
              || !applyInheritedState(id, snapshot, inert: inert, hidden: inert || hidden))
          {
            set.insert(id)
          }
          for child in snapshot.children(id) { stack.append((child, inert, hidden)) }
        }
        touched = set.union(seen)
      }
      updates = Array(set)
      placementSet.formUnion(set)
    }

    // A layout-only node can own keydown without mounting an AppKit view.
    syncMacKeyListeners(self, snapshot, revision, touched, removed, !reorderedParents.isEmpty)
    var newlyMountedIds: [UInt32] = []
    var demoted: [NSView] = []
    func detachDemotedViews() {
      let allow = !demoted.isEmpty && (recycle || rowRecycleAllowed)
      while let view = demoted.popLast() { detachView(view, recycle: allow) }
    }
    defer { detachDemotedViews() }

    let firstMount = whole && views.isEmpty
    if firstMount { views.reserveCapacity(updates.count) }
    // Postorder preserves sibling order unless a z rank or a companion view changes it.
    var inOrder = firstMount && subviews.isEmpty && !macosHasMaterial
    let orderedUpdates =
      !whole && !pool.isEmpty
      ? orderedSubtree(updates, bottomUp: false, in: snapshot, revision: revision) : updates
    var fonts = MacUpdateFonts()
    for id in orderedUpdates {
      guard let node = snapshot.node(id) else { continue }
      let projected = node.kind == SceneKind.field.rawValue && isAppToolbarChromeNode(snapshot, id)
      let tier =
        projected ? SceneTier.nothing : (routeRoots.contains(id) ? .view : snapshot.tier(node))
      // A layout-only box needs a view while hidden to contain its mounted descendants.
      if tier == .nothing,
        !(node.kind == SceneKind.box.rawValue && snapshot.firstChild(id) != nil
          && snapshot.displayNone(id))
      {
        if let old = views[id] {
          if !whole { movedParents.insert(id) }
          retireAppBoxShadow(self, id)
          if let oldParent = old.superview { markDirtyParent(oldParent) }
          retireView(id, detach: false)
          demoted.append(old)
          focusTopologyChanged = true
        }
        continue
      }
      let previous = views[id]
      let checkGlass =
        !whole && macosHasMaterial && previous is SceneBoxView && !movedParents.contains(id)
      let glass = checkGlass ? previous.flatMap(macGlassContent) : nil
      let prevZ = previous?.layer?.zPosition ?? 0
      let (view, fresh) = ensureView(
        for: id, node: node, snapshot: snapshot, pool: &pool,
        dirtyParentViews: &dirtyParentViews, focusChanged: &focusTopologyChanged)
      if previous === view, placementOnly.contains(id), !changedRoots.contains(id),
        view is SceneTextView || type(of: view) == SceneBoxView.self,
        !view.isHidden, !macScaleCollapsed(snapshot, id)
      {
        continue
      }
      if previous == nil { newlyMountedIds.append(id) }
      let nextZ = try configureView(
        view, id: id, node: node, snapshot: snapshot, fonts: &fonts, fresh: fresh)
      if nextZ != 0 { inOrder = false }
      if !whole && (previous !== view || (checkGlass && glass !== macGlassContent(view))) {
        movedParents.insert(id)
      }
      if !fresh || (node.flags & SceneFlag.suppressFocusRing) != 0 {
        syncMacFocusRing(view, node.flags)
      }
      if !fresh || macHasTitle(snapshot, id) { applyMacTitle(view, snapshot, id) }
      if !fresh || macHasPointerTarget(snapshot, id) { applyMacPointerTarget(view, snapshot, id) }
      if prevZ != nextZ, let parent = view.superview { markDirtyParent(parent) }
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
    // AppKit keeps the responder only when both parents are in the same window.
    // Attach new containers bottom-up in document order before moving retained children.
    let orderedNew = orderedSubtree(
      newlyMountedIds, bottomUp: true, in: snapshot, revision: revision)
    placementSet.subtract(newlyMountedIds)
    let placementIds: [UInt32]
    if whole {
      let newSet = orderedNew.count == updates.count ? [] : Set(orderedNew)
      placementIds =
        newSet.isEmpty ? orderedNew : orderedNew + updates.filter { !newSet.contains($0) }
    } else {
      placementIds = orderedNew + placementSet
    }

    var parentCache: [UInt32: (NSView, CGPoint, CGPoint)] = [:]
    func cachedPlacement(_ id: UInt32, _ row: ExactSceneNode? = nil) -> MacPlacement {
      guard !hasSurfaces, let pid = UInt32(exactly: snapshot.parent(id)),
        let node = row ?? snapshot.node(id)
      else {
        return placement(id, in: snapshot)
      }
      let (parent, local, abs) =
        parentCache[pid]
        ?? {
          let (p, f, a, _) = placement(pid, in: snapshot)
          let v = views[pid].map { (containerView($0), CGPoint.zero, a) } ?? (p, f.origin, a)
          parentCache[pid] = v
          return v
        }()
      return (
        parent, node.frame.offsetBy(dx: local.x, dy: local.y),
        CGPoint(x: CGFloat(node.x) + abs.x, y: CGFloat(node.y) + abs.y), grid
      )
    }
    var placedCount = 0
    for id in placementIds {
      guard let view = views[id], let node = snapshot.node(id) else { continue }
      placedCount += 1
      let extentDirty = whole || dialogsChanged || scrollExtentDirty.contains(id)
      if macosHasDialogs && isExternallyHostedAppDialog(self, id) {
        updateAppScrollExtent(view, snapshot.scrollExtent(id), extentDirty: extentDirty)
        continue
      }
      let (targetParent, frame, absOrigin, surface) = cachedPlacement(id, node)
      let snapped = surface.snapRect(frame, origin: absOrigin, in: targetParent)
      if !whole { transitions.placing(self, snapshot, id) }
      var attachedOrMoved = false
      var placedBeforeAttachment = false
      if view.superview !== targetParent {
        if let oldParent = view.superview { markDirtyParent(oldParent) }
        placedBeforeAttachment = placeNewMacNativeView(view, snapped, id, snapshot)
        if !placedBeforeAttachment && view.superview == nil && !isMacScrollView(view) {
          _ = placeMacView(view, snapped, id, snapshot)
          placedBeforeAttachment = true
        }
        targetParent.addSubview(view)
        if !whole
          && (targetParent.window != nil || targetParent.superview != nil
            || targetParent === self || (view.layer?.zPosition ?? 0) != 0
            || fieldMaterials[id] != nil)
        {
          markDirtyParent(targetParent)
        }
        focusTopologyChanged = true
        attachedOrMoved = true
      }
      updateAppScrollExtent(
        view, snapshot.scrollExtent(id), paneSize: snapped.size, extentDirty: extentDirty
      ) {
        if !placedBeforeAttachment && placeMacView(view, snapped, id, snapshot) {
          attachedOrMoved = true
        }
      }
      if node.kind == SceneKind.field.rawValue { fieldMaterials.place(view, node, snapshot) }
      if let box = view as? SceneBoxView, attachedOrMoved || whole || touched.contains(id) {
        applyAppBoxShadow(box, id, snapshot, self)
        if !appOuterShadowCarriers(self, id).isEmpty {
          inOrder = false
          if !whole && attachedOrMoved { markDirtyParent(targetParent) }
        }
      }
    }
    pool.detachUnclaimed { self.detachView($0, recycle: recycle && $1, unlink: $1) }
    detachDemotedViews()
    placementScale = grid.scale
    applyMacGroupedLines(self, snapshot, placementIds)
    applyMacSectionHeaders(
      self, snapshot, placementIds, changed: whole || newScale ? nil : touched)
    lastApplyPlacementCount = placedCount

    // Keyed siblings can trade places without changing their frames, superview or z-index.
    for id in reorderedParents {
      markDirtyParent(views[id].map(containerView) ?? cachedPlacement(id).0)
      focusTopologyChanged = true
    }

    lastApplyReorderParentCount =
      inOrder
      ? 0
      : reorderSubviews(
        in: snapshot, revision: revision, onlyParents: whole ? nil : dirtyParentViews)
    transitions.apply(self, snapshot)
    fades.apply(self, snapshot, updates)
    let reordered = !reorderedParents.isEmpty
    syncAppMenuCommands(
      self, snapshot, revision, whole: whole, changed: touched.union(resnapRoots), removed: removed,
      reordered: reordered)
    if macosHasNavChrome {
      syncAppToolbarChrome(
        self, snapshot, revision, whole: whole, changed: touched, removed: removed,
        reordered: reordered)
    }
    if macosHasSceneAdmission {
      applyAppColourScopes(
        self, snapshot, revision, whole: whole, changed: touched, removed: removed)
      syncAppCaretRevision(self, revision, focusTopologyChanged || reordered)
    }
    syncMacTabs(self, snapshot, placementIds)
    syncMacWorkspace(self, snapshot, whole, touched, removed, revision)
    positions.apply(self, revision, touched)
    drainMacWorldCommands(self)

    applyMacAutofocus(newlyMountedIds, in: snapshot, notifyEngine: true, revision: revision)

    if focusTopologyChanged {
      keyViewLoopDirty = true
      if isWindowKey { restoreRootResponder() }
    }
    if macosHasSceneAdmission || macosHasNavChrome, let window {
      let title = snapshotDocumentTitle(self, snapshot)
      if !title.isEmpty, window.title != title { window.title = title }
    }
  }

  @discardableResult
  private func retireView(_ id: UInt32, detach: Bool = true, recycle: Bool = false) -> NSView? {
    MacImageResults.reset(self, id: id)
    hiddenByScene.remove(id)
    guard let view = views.removeValue(forKey: id) else { return nil }
    fieldMaterials.remove(id)
    retireMacNativeView(view)
    retireMacVideo(view)
    if detach {
      detachView(view, recycle: recycle)
      return nil
    }
    return view
  }

  private func detachView(_ view: NSView, recycle: Bool = false, unlink: Bool = true) {
    if macosHasMaterial, let box = view as? SceneBoxView {
      removeAppMaterialFromBox(box, savingFor: self)
    }
    if unlink { view.removeFromSuperview() }
    if recycle { retiredViews.save(view) }
  }

  private func mountedParent(of id: UInt32, in snapshot: Snapshot) -> NSView {
    var at = snapshot.parent(id)
    while let pid = UInt32(exactly: at) {
      if let view = views[pid] { return containerView(view) }
      at = snapshot.parent(pid)
    }
    return self
  }

  func applyMacAutofocus(
    _ ids: [UInt32], in snapshot: Snapshot, notifyEngine: Bool, revision: Revision? = nil
  ) {
    var candidates = ids.filter { id in
      guard let node = snapshot.node(id) else { return false }
      return node.flags & (SceneFlag.autofocus | SceneFlag.disabled) == SceneFlag.autofocus
        && !snapshot.inert(id)
    }
    // Incremental updates come from a set. Competing targets can have different mounted parents.
    if let revision, revision.header.whole == 0, candidates.count > 1 {
      candidates = orderedSubtree(
        candidates, bottomUp: false, in: snapshot, revision: revision, fromRoots: true)
    }
    for id in candidates {
      if focusMacNodeById(id, notifyEngine: notifyEngine) { return }
    }
  }

  private func orderedSubtree(
    _ ids: [UInt32], bottomUp: Bool, in snapshot: Snapshot, revision: Revision,
    fromRoots: Bool = false
  ) -> [UInt32] {
    guard ids.count > 1 else { return ids }
    let targetSet = Set(ids)
    var active = Set<UInt32>()
    active.reserveCapacity(ids.count)
    var parents = Set<UInt32>()
    var hasRoot = false
    for id in ids {
      var cur = id
      while active.insert(cur).inserted {
        guard let pid = UInt32(exactly: snapshot.parent(cur)) else {
          hasRoot = true
          break
        }
        if !fromRoots && !targetSet.contains(pid) && views[pid] != nil {
          parents.insert(pid)
          break
        }
        cur = pid
      }
    }
    var out: [UInt32] = []
    out.reserveCapacity(ids.count)
    func emit(_ id: UInt32) {
      if !bottomUp && targetSet.contains(id) { out.append(id) }
      for child in snapshot.children(id) where active.contains(child) { emit(child) }
      if bottomUp && targetSet.contains(id) { out.append(id) }
    }
    if hasRoot {
      for root in revision.children.prefix(Int(revision.header.roots)) where active.contains(root) {
        emit(root)
      }
    }
    for parent in parents {
      for child in snapshot.children(parent) where active.contains(child) { emit(child) }
    }
    return out
  }

  private func ensureView(
    for id: UInt32, node: ExactSceneNode, snapshot: Snapshot, pool: inout MacRetirePool,
    dirtyParentViews: inout [ObjectIdentifier: NSView], focusChanged: inout Bool
  ) -> (NSView, Bool) {
    func install(_ view: NSView, reused: Bool = false) -> (NSView, Bool) {
      views[id] = view
      if reused { recycledViewCount += 1 } else { createdViewCount += 1 }
      focusChanged = true
      return (view, !reused)
    }
    let existing = views[id]
    func reuse(_ matches: (NSView) -> Bool, make: () -> NSView) -> (NSView, Bool) {
      if let existing, matches(existing) { return (existing, false) }
      retireView(id)
      return install(make())
    }
    func reusePooled(_ slot: UInt8) -> (NSView, Bool)? {
      guard !pool.isEmpty,
        let view = pool.take(slot, preferredParent: mountedParent(of: id, in: snapshot))
      else { return nil }
      MacTransitions.reset(view)
      if view.alphaValue != 1 { view.alphaValue = 1 }
      if view.isHidden { view.isHidden = false }
      if let layer = view.layer, !CATransform3DIsIdentity(layer.transform) {
        layer.transform = CATransform3DIdentity
      }
      if let box = view as? SceneBoxView {
        box.resetForRecycle(newId: id)
      } else if let text = view as? SceneTextView {
        text.resetForRecycle()
      }
      if let parent = view.superview { dirtyParentViews[ObjectIdentifier(parent)] = parent }
      return install(view, reused: true)
    }

    if isImageSceneKind(node.kind) { return reuse(isMacImageView) { makeMacImageView(id) } }
    if isSvgSceneKind(node.kind) { return reuse(isMacVectorView) { makeMacVectorView(id) } }
    if let surface = macReaderView(node.kind, existing) ?? macNativeView(node.kind, existing)
      ?? macFormControlView(node.kind, existing, id)
    {
      return reuse({ $0 === surface }) { surface }
    }
    if isVideoSceneKind(node.kind) { return reuse(isMacVideoView) { makeMacVideoView(id) } }
    if isWorldSceneKind(node.kind) { return reuse(isMacWorldView) { makeMacWorldView() } }
    let kind = SceneKind(rawValue: node.kind) ?? .box
    let wantedType: NSView.Type
    switch kind {
    case .text:
      if (node.flags & SceneFlag.pressable) != 0 {
        return reuse({ $0 is SceneLinkTextView }) { SceneLinkTextView(nodeId: id, frame: .zero) }
      }
      let wantGlyph = hasGlyphLinesRow(snapshot, id)
      if let existing,
        wantGlyph ? isMacGlyphTextView(existing) : (existing is SceneTextView)
      {
        return (existing, false)
      }
      retireView(id)
      if !wantGlyph, let pooled = reusePooled(2) { return pooled }
      if let saved = wantGlyph ? retiredViews.glyphs.popLast() : retiredViews.labels.popLast() {
        return install(saved, reused: true)
      }
      return install(wantGlyph ? makeMacGlyphTextView() : SceneTextView(frame: .zero))
    case .field:
      let multiline = (node.flags & SceneFlag.fieldMultiline) != 0
      let hints = multiline ? nil : snapshotFieldHints(snapshot, id)
      if let existing,
        matchesMacFieldView(existing, multiline: multiline, hints: hints)
      {
        return (existing, false)
      }
      retireView(id)
      let (field, reused) = makeMacFieldView(id, multiline: multiline, hints: hints, host: self)
      return install(field, reused: reused)
    case .scroll:
      return reuse(isMacScrollView) { makeMacScrollView(id, host: self) }
    case .progress:
      wantedType = SceneProgressView.self
    case .pressable, .button:
      wantedType = AppSceneControl.self
    default:
      wantedType =
        (node.flags & SceneFlag.pressable != 0) ? AppSceneControl.self : SceneBoxView.self
    }

    if let existing, type(of: existing) == wantedType { return (existing, false) }
    retireView(id)
    if wantedType == SceneProgressView.self { return install(SceneProgressView(nodeId: id)) }
    if wantedType == AppSceneControl.self {
      return reusePooled(1) ?? install(AppSceneControl(nodeId: id))
    }
    let fixedFrame =
      !isClosedAppDialog(self, id, snapshot) && !isExternallyHostedAppDialog(self, id)
    if fixedFrame {
      if let pooled = reusePooled(0) { return pooled }
      if let box = retiredViews.boxes.popLast() {
        box.nodeId = id
        return install(box, reused: true)
      }
    }
    let box = SceneBoxView(nodeId: id)
    if !fixedFrame { box.translatesAutoresizingMaskIntoConstraints = true }
    return install(box)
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

  @discardableResult
  private func configureView(
    _ view: NSView, id: UInt32, node: ExactSceneNode, snapshot: Snapshot,
    fonts: inout MacUpdateFonts, fresh: Bool = false
  ) throws -> CGFloat {
    let disabled = (node.flags & SceneFlag.disabled) != 0
    let inert = snapshot.inert(id)
    let closedDialog = macosHasDialogs && isClosedAppDialog(self, id, snapshot)
    if closedDialog {
      hiddenByScene.remove(id)
      if !view.isHidden { view.isHidden = true }
    } else if snapshot.displayNone(id) || routeRoots.hides(id) || macScaleCollapsed(snapshot, id) {
      if !view.isHidden {
        view.isHidden = true
        hiddenByScene.insert(id)
      }
    } else if hiddenByScene.remove(id) != nil {
      view.isHidden = false
    }
    // AppKit can draw a button bezel beyond a zero-size projected header.
    if inert, fresh || !view.isHidden, macHeaderCovered(snapshot, id) { view.isHidden = true }
    let axHidden = inert || snapshot.hiddenByAuthor(id)
    let pressable = (node.flags & SceneFlag.pressable) != 0
    let focusable = (node.flags & SceneFlag.focusable) != 0

    let effect = macosHasVisualEffects ? snapshotEffectRow(snapshot, id) : nil
    let opacity: CGFloat = effect.map { CGFloat($0.opacity) } ?? 1
    let pointerNone = effect?.interactive == 0
    if (!fresh || opacity != 1) && view.alphaValue != opacity { view.alphaValue = opacity }

    let order: ExactScenePaintOrder? = snapshot.row(id, .paintorder)
    let z = MacHeaderFace.pins(node) ? CGFloat(UInt32.max) + 1 : CGFloat(order?.rank ?? 0)
    if !fresh || z != 0, let layer = view.layer, layer.zPosition != z { layer.zPosition = z }

    let identifier = testIds[id]
    if try configureMacGlyphTextView(view, id, snapshot, self, identifier)
      || configureMacImageView(view, id, node, snapshot, self, identifier)
      || configureMacVectorView(view, id, snapshot, self, identifier)
      || configureMacNativeView(view, self, node, disabled || inert || pointerNone)
      || configureMacReader(view, id, node, snapshot, self, identifier)
      || configureMacVideoView(view, self, id, snapshot, identifier, disabled || inert, pointerNone)
      || configureMacWorldView(view, id, snapshot, self, identifier)
    {
      return z
    }

    if configureMacFieldView(view, id, node, snapshot, self, disabled, inert, identifier, &fonts)
      || configureMacFormControlView(view, id, node, snapshot, self, disabled, inert, identifier)
    {
      // AppKit exposes the cell of a field or button, but the view of a switch or text area.
      let target = macFocusTargetView(view)
      let element: NSAccessibilityProtocol = (target as? NSControl)?.cell ?? target
      if element.isAccessibilityElement() == axHidden {
        element.setAccessibilityElement(!axHidden)
      }
      return z
    }

    func configureBoxCommon(_ box: SceneBoxView, paint: ExactScenePaint?) {
      box.paint = paint
      box.pointerEventsNone = pointerNone
      box.isDisabled = disabled || inert
      box.isPressable = pressable
      box.isFocusableNode = focusable || pressable
      box.listensHover = (node.flags & SceneFlag.nativeHover) != 0
      box.listensKey = (node.flags & SceneFlag.fieldKey) != 0
      box.hitSlop =
        (snapshot.row(id, .slop) as ExactSceneSlop?).map {
          NSEdgeInsets(
            top: CGFloat($0.top), left: CGFloat($0.left),
            bottom: CGFloat($0.bottom), right: CGFloat($0.right))
        } ?? NSEdgeInsets()
      box.applyClip(snapshot.row(id, .cliprect))
    }

    let linkText = view as? SceneLinkTextView
    if let textView = linkText?.textView ?? (view as? SceneTextView) {
      if linkText == nil { textView.backgroundTransition.configure(snapshot, node) }
      let ts: ExactSceneTextStyle? = snapshot.row(id, .textstyle)
      let clampInfo = snapshotTextStyleExtra(ts ?? .init())
      let font = fonts.textFont(self, snapshot, id, ts, clampInfo)
      let ink: ExactSceneTextColour? = snapshot.row(id, .textcolour)
      let effectiveClamp = macWhitespaceIsNowrap(clampInfo.whitespace) ? 1 : Int(clampInfo.clamp)
      let rawText = snapshot.text(id)
      let runs =
        linkText != nil && rawText.isEmpty
        ? MacInlineRuns() : MacInlineRuns(self, snapshot, id, rawText, &fonts)
      let isInsideLink: Bool = {
        if ink != nil { return false }
        if linkText != nil { return true }
        var at = snapshot.parent(id)
        while at >= 0 {
          if snapshot.role(UInt32(at)) == .link { return true }
          at = snapshot.parent(UInt32(at))
        }
        return false
      }()
      let defaultLinkLight: UInt32 = 0x0066_CCFF
      let defaultLinkDark: UInt32 = 0x409C_FFFF
      textView.axHidden = linkText != nil || axHidden
      textView.configure(
        text: rawText, font: font,
        lightInk: ink?.light ?? (isInsideLink ? defaultLinkLight : 0),
        darkInk: ink?.dark ?? (isInsideLink ? defaultLinkDark : 0),
        hasInk: ink != nil || isInsideLink, alignment: macTextAlignment(ts),
        decoration: clampInfo.decoration, spacing: clampInfo.spacing,
        lineHeight: clampInfo.lineHeightSet != 0 ? CGFloat(clampInfo.lineHeight) : nil,
        clamp: effectiveClamp, ellipsis: clampInfo.overflow == 1, whitespace: clampInfo.whitespace,
        paint: snapshot.row(id, .paint), runs: runs)
      guard let linkText else {
        textView.syncMacIdentifier(identifier ?? "")
        MacParagraph.configure(self, textView, snapshot, id, !inert && !disabled, pointerNone)
        return z
      }
      configureBoxCommon(linkText, paint: nil)
      let name = snapshot.name(id)
      linkText.syncAccessibility(
        role: mapAppKitRole(snapshot.role(id), pressable: true).0,
        label: name.isEmpty ? rawText : name, identifier: identifier ?? "",
        enabled: !disabled && !inert, hidden: axHidden)
      linkText.onPress = { [weak self] in _ = self?.performAccessiblePress(id, mouse: $0) }
      return z
    }

    if configureMacScrollView(view, id, snapshot, self, identifier, axHidden) { return z }

    if let box = view as? SceneBoxView {
      let hadReusable = box.canReusePaint
      let previous = hadReusable ? box.paint : nil
      NativeGradient.configure(box, snapshot, id)
      box.backgroundTransition.configure(snapshot, node)
      let paint: ExactScenePaint? = snapshot.row(id, .paint)
      box.headerFace = MacHeaderFace()
      configureBoxCommon(box, paint: paint)
      box.listensContextMenu = appContextTarget(snapshot, node)
      if disabled && opacity == 1 && (pressable || node.kind == SceneKind.button.rawValue) {
        view.alphaValue = 0.45
      }
      if !(hadReusable && box.canReusePaint && macPaintMatches(previous, paint)) {
        box.needsDisplay = true
      }

      if macosHasMaterial { applyAppMaterialOnBox(box, id, snapshot, self, closed: closedDialog) }
      if !fresh { applyAppBoxShadow(box, id, snapshot, self) }

      var (role, subrole) = mapAppKitRole(
        snapshot.role(id), pressable: pressable, named: { !snapshot.name(id).isEmpty })
      if let progress = box as? SceneProgressView {
        let authored: ExactSceneAuthored? = snapshot.row(id, .authored)
        let value = authored.flatMap {
          $0.state & macValuedMask != 0 ? Double($0.value) / 1_000_000 : nil
        }
        progress.configureProgress(value)
        role = value == nil ? .busyIndicator : .progressIndicator
        subrole = nil
      }
      let caption = node.kind == SceneKind.button.rawValue ? buttonCaption(id, in: snapshot) : nil
      let label =
        caption.flatMap { (snapshot.row(id, .label) as ExactSceneLabel?) == nil ? $0.title : nil }
        ?? snapshot.name(id)
      box.syncAccessibility(
        role: role, subrole: subrole, label: label, identifier: identifier ?? "",
        enabled: !disabled && !inert, hidden: axHidden)

      if let control = box as? SceneControlView {
        bindDragLink(control, node, snapshot)
        bindSpringLink(control, node, snapshot)
        syncMacChoice(control, snapshot)
        control.onPress = { [weak self] in _ = self?.performAccessiblePress(id, mouse: $0) }
        if let caption {
          let owner = caption.owner
          let size = CGFloat(snapshot.font(owner) ?? Float(NSFont.systemFontSize))
          let ts: ExactSceneTextStyle? = snapshot.row(owner, .textstyle)
          let font = fonts.resolve(size: size, weight: ts?.weight ?? 0, slant: 0, numeric: 0)
          let hasBackdrop =
            macosHasMaterial && control.subviews.first.map(isAppBackdropSubview) == true
          let face = control.applyNativeButton(
            title: caption.title, font: font, ink: snapshot.row(owner, .textcolour),
            drawBezel: paint == nil && !hasBackdrop, bezels: buttonBezels)
          configureMacButtonSymbol(face, caption.symbol, leading: caption.leading, snapshot, self)
        } else {
          control.clearNativeButton()
        }
      }
    }
    return z
  }

  private func containerView(_ v: NSView) -> NSView {
    macScrollDocumentContainer(v) ?? macGlassContent(v) ?? v
  }

  func placement(_ id: UInt32, in snapshot: Snapshot) -> MacPlacement {
    let grid = PixelGrid(scale: textScale)
    func surface(_ pane: NSView) -> PixelGrid {
      guard let owner = pane.window, owner !== window else { return grid }
      return PixelGrid(scale: macRasterScale(pane, owner.backingScaleFactor))
    }
    guard let node = snapshot.node(id) else { return (self, .zero, .zero, grid) }
    var frame = node.frame
    let sheets = routeOwners.hasMounts
    if sheets, let pane = routeOwners.pane(id, node.generation) {
      frame.origin = routeOwners.localOrigin(id, node.generation, frame.origin)
      return (pane, frame, frame.origin, surface(pane))
    }
    var absOrigin = frame.origin
    var at = snapshot.parent(id)
    var parent: NSView?
    while let pid = UInt32(exactly: at), let pn = snapshot.node(pid) {
      if parent == nil {
        parent = views[pid].map(containerView)
        if parent == nil { frame = frame.offsetBy(dx: CGFloat(pn.x), dy: CGFloat(pn.y)) }
      }
      // New containers mount bottom-up. Their window may still be nil.
      if sheets, let pane = routeOwners.pane(pid, pn.generation) {
        let local = routeOwners.localOrigin(pid, pn.generation, pn.frame.origin)
        let origin = CGPoint(x: absOrigin.x + local.x, y: absOrigin.y + local.y)
        return (parent ?? pane, frame, origin, surface(pane))
      }
      if macosHasDialogs, isExternallyHostedAppDialog(self, pid), let content = views[pid] {
        return (parent ?? content, frame, absOrigin, surface(content))
      }
      absOrigin = CGPoint(x: absOrigin.x + CGFloat(pn.x), y: absOrigin.y + CGFloat(pn.y))
      at = snapshot.parent(pid)
    }
    return (parent ?? self, frame, absOrigin, grid)
  }

  func resnapDescendants(_ id: UInt32, in snapshot: Snapshot) {
    let ids = snapshot.subtree(snapshot.children(id))
    for child in ids {
      guard let view = views[child], !isExternallyHostedAppDialog(self, child) else { continue }
      let (target, frame, origin, grid) = placement(child, in: snapshot)
      _ = placeMacView(view, grid.snapRect(frame, origin: origin, in: target), child, snapshot)
    }
    applyMacGroupedLines(self, snapshot, ids)
    applyMacSectionHeaders(self, snapshot, ids, changed: nil)
  }

  @discardableResult
  private func reorderSubviews(
    in snapshot: Snapshot, revision: Revision, onlyParents: [ObjectIdentifier: NSView]?
  ) -> Int {
    var byParent: [ObjectIdentifier: (NSView, [(UInt32, NSView)])] = [:]
    if let onlyParents {
      byParent = onlyParents.compactMapValues { parent in
        let ordered = orderedDirectChildren(of: parent, in: snapshot, revision: revision)
        return ordered.isEmpty ? nil : (parent, ordered)
      }
    } else {
      for id in snapshot.all {
        guard let view = views[id], let parent = view.superview else { continue }
        byParent[ObjectIdentifier(parent), default: (parent, [])].1.append((id, view))
      }
    }
    var reordered = 0
    // Reorder via `sortSubviews` so AppKit never resigns `firstResponder` during sibling reorder.
    // Keep backdrop views behind scene children and sort siblings stably by `(zPosition, order)`.
    for (_, (parent, rawDesired)) in byParent {
      let orderedNodes =
        rawDesired.count > 1 && rawDesired.contains { ($0.1.layer?.zPosition ?? 0) != 0 }
        ? rawDesired.enumerated().sorted { a, b in
          let za = a.element.1.layer?.zPosition ?? 0
          let zb = b.element.1.layer?.zPosition ?? 0
          return za == zb ? a.offset < b.offset : za < zb
        }.map(\.element) : rawDesired
      var desired: [NSView] = []
      desired.reserveCapacity(orderedNodes.count)
      for (nid, v) in orderedNodes {
        for carrier in appOuterShadowCarriers(self, nid) where carrier.superview === parent {
          desired.append(carrier)
        }
        if let background = fieldMaterials[nid] { desired.append(background) }
        desired.append(v)
      }
      let existingBackdrop = parent.subviews.filter { isAppBackdropSubview($0) }
      let fullDesired = existingBackdrop.isEmpty ? desired : existingBackdrop + desired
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
    withUnsafeMutablePointer(to: &rank) { ptr in
      parent.sortSubviews(
        { a, b, raw in
          let table = raw!.assumingMemoryBound(to: [ObjectIdentifier: Int].self).pointee
          let ra = table[ObjectIdentifier(a)] ?? Int.max
          let rb = table[ObjectIdentifier(b)] ?? Int.max
          return ra < rb ? .orderedAscending : (ra > rb ? .orderedDescending : .orderedSame)
        }, context: ptr)
    }
  }

  // The session owns the scene roots. Only layout-only nodes flatten into their parent.
  private func orderedDirectChildren(
    of parent: NSView, in snapshot: Snapshot, revision: Revision
  ) -> [(UInt32, NSView)] {
    var out: [(UInt32, NSView)] = []
    func collect(_ id: UInt32) {
      if let view = views[id] {
        if view.superview === parent { out.append((id, view)) }
      } else {
        for child in snapshot.children(id) { collect(child) }
      }
    }
    if parent === self {
      for id in revision.children.prefix(Int(revision.header.roots)) { collect(id) }
    } else if let owner = (parent as? SceneBoxView)?.nodeId ?? macScrollDocumentNode(parent)
      ?? macGlassOwner(parent)
    {
      for child in snapshot.children(owner) { collect(child) }
    } else {
      for id in snapshot.all {
        if let view = views[id], view.superview === parent { out.append((id, view)) }
      }
    }
    return out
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
        box.invalidateLayer()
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
func mapAppKitRole(_ role: SceneRole, pressable: Bool, named: () -> Bool = { true }) -> MacAXRole {
  if role == .region { return (.group, named() ? .init(rawValue: "AXLandmarkRegion") : nil) }
  if let mapped = axRoles[role] { return mapped }
  return (pressable && role != .group && role != .dialog ? .button : .group, nil)
}

typealias MacAXRole = (NSAccessibility.Role, NSAccessibility.Subrole?)
private func axGroup(_ raw: String) -> MacAXRole { (.group, .init(rawValue: raw)) }
private let axRoles: [SceneRole: MacAXRole] = [
  .button: (.button, nil), .heading: (.staticText, nil), .text: (.staticText, nil),
  .textbox: (.textField, nil), .searchbox: (.textField, .searchField), .list: (.list, nil),
  .listbox: (.list, nil), .listitem: (.row, nil), .row: (.row, nil),
  .treeitem: (.row, .outlineRow), .tree: (.outline, nil), .table: (.table, nil),
  .grid: (.table, nil), .cell: (.cell, nil), .gridcell: (.cell, nil),
  .columnheader: (.cell, nil), .rowheader: (.cell, nil), .checkbox: (.checkBox, nil),
  .radio: (.radioButton, nil), .link: (.link, nil), .slider: (.slider, nil),
  .meter: (.levelIndicator, .init(rawValue: "AXMeter")), .toolbar: (.toolbar, nil),
  .main: axGroup("AXLandmarkMain"), .navigation: axGroup("AXLandmarkNavigation"),
  .complementary: axGroup("AXLandmarkComplementary"), .search: axGroup("AXLandmarkSearch"),
  .article: axGroup("AXDocumentArticle"), .note: axGroup("AXDocumentNote"),
  .tooltip: axGroup("AXUserInterfaceTooltip"), .application: axGroup("AXWebApplication"),
  .code: axGroup("AXCodeStyleGroup"),
]

// Keep only the first few system faces for this update. Custom faces belong to the window.
struct MacUpdateFonts {
  private var faces: [(key: (CGFloat, UInt32, UInt32, UInt32, UInt32), font: NSFont)] = []

  @MainActor mutating func textFont(
    _ host: SessionView, _ snapshot: Snapshot, _ id: UInt32,
    _ row: ExactSceneTextStyle?, _ style: MacTextStyleExtra?
  ) -> NSFont {
    let heading: ExactSceneHeading? = snapshot.row(id, .heading)
    let size = CGFloat(heading?.size ?? snapshot.font(id) ?? Float(NSFont.systemFontSize))
    let weight = row?.weight ?? heading?.weight ?? 0
    let (family, slant, numeric) = (style?.family ?? 0, style?.slant ?? 0, style?.numeric ?? 0)
    return resolveMacCustomFont(host, family, size, weight, slant, numeric)
      ?? resolve(size: size, weight: weight, slant: slant, numeric: numeric, family: family)
  }

  mutating func resolve(
    size: CGFloat, weight: UInt32, slant: UInt32, numeric: UInt32, family: UInt32 = 0,
    using lookup: (CGFloat, UInt32, UInt32, UInt32, UInt32) -> NSFont = resolveMacFont
  ) -> NSFont {
    let key = (size, weight, slant, numeric, family)
    if let hit = faces.first(where: { $0.key == key }) { return hit.font }
    let font = lookup(size, weight, slant, numeric, family)
    if faces.count < 8 { faces.append((key, font)) }
    return font
  }
}
