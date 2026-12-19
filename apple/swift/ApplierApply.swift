import UIKit

extension SessionView {
  private func collectAutofocus<T>(_ node: T, replacing old: T?, into ids: inout [UInt32]) {}

  @discardableResult
  func apply(_ revision: Revision) throws -> [UInt32] {
    #if REPORTS
      let wasApplying = reports.applying
      reports.applying = true
      defer { reports.applying = wasApplying }
    #endif
    #if FIELD
      applyingFieldRevision = true
      defer { applyingFieldRevision = false }
    #endif
    #if NAVIGATION
      defer { finishPendingPops() }
    #endif
    #if IMAGES && DEVELOPMENT
      let imageStart = CACurrentMediaTime()
      configuredImages = []
      defer {
        imageBatch = [
          "configured": configuredImages,
          "milliseconds": (CACurrentMediaTime() - imageStart) * 1000,
          "requests": imageLoader.requests,
        ]
      }
    #endif
    let prevAnim = UIView.areAnimationsEnabled
    let inheritResize = prevAnim && resizingWindowOwner(self)
    UIView.setAnimationsEnabled(false)
    defer { UIView.setAnimationsEnabled(prevAnim) }
    #if NOTES && DEVELOPMENT && !RESIDENT
      let previous = try beginWork()
      defer {
        if snapshot?.header.revision == revision.header.revision { endWork(previous, revision) }
      }
    #endif
    #if DEVELOPMENT
      revisionWork = [:]
    #endif
    guard let snapshot = snapshot else { return [] }
    var autofocus: [UInt32] = []
    #if NAVIGATION
      guard revision.entries.allSatisfy({ ScenePresentation(rawValue: $0.presentation) != nil })
      else {
        throw NSError(
          domain: "unknown scene entry presentation; update the platform adapter", code: 1)
      }
    #else
      guard revision.entries.isEmpty else {
        throw NSError(
          domain: "entry rows need the router adapter; select navigation at build", code: 1)
      }
    #endif
    defer { refreshTextSelection(self) }
    let whole = revision.header.whole != 0
    #if ACCESSIBILITY_HIDDEN
      let (projectHidden, projectUnmountedHidden) = hiddenProjection(snapshot, revision)
    #endif
    guard
      revision.nodes.allSatisfy({
        SceneKind(rawValue: $0.kind) != nil
          && Int($0.children_offset) + Int($0.children_count) <= revision.children.count
      })
    else {
      throw NSError(domain: "invalid node or child range; republish valid scene records", code: 1)
    }
    var (geometry, replaced, generations, reordered, movedChildren, viewlessReordered) = (
      [UInt32](), [UInt32](), [UInt32](), [UInt32](), [UInt32](), [UInt32]()
    )
    var (oldChildren, gates) = ([UInt32: [UInt32]](), Set<UInt32>())
    #if COLOUR_SCOPES
      let appliesScopes = needsColourScopes(revision)
      #if DEVELOPMENT
        if appliesScopes {
          scopeTraversals = [0, 0, snapshot.all.count]
          worked("scope-attempt", 0)
        }
      #endif
    #endif
    #if AUTHORED_INERT && RESIDENT && !CANVAS
      var inertRoots: [UInt32]? = authoredInert == true && !whole ? [] : nil
    #elseif AUTHORED_INERT
      var inertRoots: [UInt32]? = whole ? nil : []
    #elseif STATUS_ANNOUNCEMENTS
      let inertRoots: [UInt32]? = nil
    #endif
    #if SCROLL || NOTES
      var translated = Set<UInt32>()
    #endif
    let shapeFlags = viewShapeFlags() | SceneFlag.stickyTopHeader
    for n in revision.nodes {
      let old = snapshot.node(n.node)
      collectAutofocus(n, replacing: old, into: &autofocus)
      #if AUTHORED_INERT
        if inertRoots != nil && ((old?.flags ?? 0) ^ n.flags) & SceneFlag.authoredInert != 0 {
          inertRoots?.append(n.node)
        }
      #endif
      let shape =
        old == nil || old!.tier != n.tier || old!.kind != n.kind || old!.generation != n.generation
        || ((old!.flags ^ n.flags) & shapeFlags) != 0
      if shape || old!.frame != n.frame { geometry.append(n.node) }
      if shape || old?.flags != n.flags { gates.insert(n.node) }
      if shape { replaced.append(n.node) }
      if let old, old.generation != n.generation { generations.append(n.node) }
      // A frame change carries the entire child list. Equal lists already
      // establish every parent link, even when a title moves a long column.
      let oldKids = snapshot.children(n.node)
      #if SCROLL || NOTES
        // A moving inset can translate direct rows without changing their content.
        if !whole, !shape, let old, old.x != n.x || old.y != n.y,
          old.width == n.width, old.height == n.height,
          n.children_count == 0, oldKids.isEmpty,
          let view = views[n.node], view.superview is UIScrollView,
          (n.kind == SceneKind.text.rawValue && isScrollLabel(type(of: view)))
            || (n.kind == SceneKind.box.rawValue && type(of: view) == PlatformBox.self)
        {
          translated.insert(n.node)
        }
      #endif
      let start = Int(n.children_offset)
      let children = revision.children[start..<(start + Int(n.children_count))]
      guard !oldKids.elementsEqual(children) else { continue }
      for child in children where snapshot.parent(child) != Int64(n.node) {
        geometry.append(child)
        movedChildren.append(child)
      }
      if views[n.node] != nil {
        oldChildren[n.node] = oldKids
      } else {
        viewlessReordered.append(n.node)
      }
      reordered += oldKids
      reordered += children
    }
    let newRoots = Array(revision.children.prefix(Int(revision.header.roots)))
    let movedRoots = newRoots.filter { snapshot.parent($0) >= 0 }
    geometry += movedRoots
    #if CANVAS_DEVELOPMENT
      let oldRoots = snapshot.all.filter {
        canvasRootVisits += 1
        return snapshot.parent($0) < 0
      }
    #else
      let oldRoots = mountedRoots
    #endif
    let rootsChanged = oldRoots != newRoots
    func removedNodes(_ table: SceneTable) -> [UInt32] {
      revision.removals.compactMap {
        $0.table == table.rawValue ? UInt32(truncatingIfNeeded: $0.key) : nil
      }
    }
    func containerID(_ id: UInt32) -> Int64? {
      guard let parent = placement(id)?.0 else { return nil }
      return parent === self ? -1 : Int64(parent.tag)
    }
    #if NAVIGATION
      let removedEntries = Set(
        revision.removals.filter { $0.table == SceneTable.entry.rawValue }.map(\.key))
      #if BACK_GUARDS
        let navChanged =
          whole || !removedEntries.isEmpty
          || (backGuardsActive
            ? changesNavigation(revision.entries, from: snapshot) : !revision.entries.isEmpty)
        let entryChanges = navChanged ? revision.entries : UnsafeBufferPointer(start: nil, count: 0)
      #else
        let entryChanges = revision.entries
        let navChanged = whole || !entryChanges.isEmpty || !removedEntries.isEmpty
      #endif
      let oldEntries = navChanged ? snapshot.entries : []
      let changedVisits = Set(entryChanges.map(\.visit)).union(removedEntries)
      let outlets = Set(
        entryChanges.map(\.outlet)
          + oldEntries.filter { changedVisits.contains($0.visit) }.map(\.outlet))
      #if NATIVE_HINTS
        let (oldStack, newStack) = (
          oldEntries.first { $0.presented_stack != 0 }?.presented_stack,
          entryChanges.first { $0.presented_stack != 0 }?.presented_stack
        )
        let switchesTab = !whole && oldStack != nil && newStack != nil && oldStack != newStack
        let relevantEntries = oldEntries.filter {
          oldStack == nil || $0.presented_stack != 0 || changedVisits.contains($0.visit)
        }
      #else
        let (switchesTab, relevantEntries) = (false, oldEntries)
      #endif
      let entryRoots = relevantEntries.filter {
        outlets.contains($0.outlet) || removedEntries.contains($0.visit)
      }.map(\.node)
      let entryNodes = Set(relevantEntries.map(\.node) + entryChanges.map(\.node))
      let coveredEntries = entryNodes.filter { snapshot.inert($0) }
      var containers = Set<Int64>()
      if !switchesTab {
        containers.formUnion(
          (entryRoots + entryChanges.map(\.node)).filter { $0 != 0 }.compactMap(containerID))
      }
      #if ROUTED_PAINT
        let fillChanges =
          revision.paints.compactMap { p -> UInt32? in
            let old: ExactScenePaint? = snapshot.row(p.node, .paint)
            return old?.background_light == p.background_light
              && old?.background_dark == p.background_dark ? nil : p.node
          }
          + removedNodes(.paint)
      #endif
    #else
      var containers = Set<Int64>()
      let (entryNodes, navChanged) = (Set<UInt32>(), false)
    #endif
    let writes = ScrollPositionWrites(revision, snapshot, replacing: replaced)
    let removed = removedNodes(.node)
    let recycle = prepareRowRecycle(snapshot, revision, removed)
    if rootsChanged { containers.insert(-1) }
    #if SCROLL || NOTES
      func scrollAncestor(_ id: UInt32) -> UInt32? {
        var at = snapshot.parent(id)
        while at >= 0 {
          if let view = views[UInt32(at)], view is UIScrollView && !(view is UITextView) {
            return UInt32(at)
          }
          at = snapshot.parent(at)
        }
        return nil
      }
      var scrolls = Set((geometry + removed).compactMap(scrollAncestor))
    #endif
    let trackReadouts = chromeReadoutsEnabled(self)
    #if NAV_CHROME
      let nativeScrollRemoved =
        nativeViewType(self) != nil
        && removed.contains {
          views[$0].map { affectsNativeRootScroll(self, $0) }
            ?? (snapshot.node($0)?.kind == SceneKind.nativeview.rawValue)
        }
      var removedChromeItemRoutes = Set<UInt32>()
      for r in revision.removals
      where r.table == SceneTable.chromeitem.rawValue
        || (trackReadouts && r.table == SceneTable.node.rawValue)
      {
        let id = UInt32(truncatingIfNeeded: r.key)
        if let old: ExactSceneChromeItem = snapshot.row(id, .chromeitem) {
          removedChromeItemRoutes.insert(old.route)
          if (old.flags & chromeReadoutFlag) != 0 { gates.insert(id) }
        }
      }
      for r in revision.chrome_items
      where trackReadouts && (r.flags & chromeReadoutFlag) != 0 {
        gates.insert(r.node)
      }
    #endif
    #if SCROLL && VIEWPORT && NAV_CHROME
      // Navigation can retag a controller without moving its view.
      var checkScrollRoutes = navChanged && !scrollInsets.routes.isEmpty
      // Removing an inline header can briefly enlarge the list before
      // UIKit reveals the bar. Save the reader before that frame clamps it.
      var barReaders: [(UInt32, UIScrollView, ViewportScrollInsets.Position)] = []
      let insetBarChanges =
        revision.chrome.compactMap { row -> UInt32? in
          let old = chrome(row.node)
          guard ((old?.bar ?? 2) == 2) != (row.bar == 2) else { return nil }
          if old != nil, row.bar != 2, row.scroll != 0,
            scrollInsets.routes[row.scroll] == .some(row.node),
            let list = views[row.scroll] as? UIScrollView
          {
            let position = ViewportScrollInsets.Position(list)
            if !position.top { barReaders.append((row.scroll, list, position)) }
          }
          return row.node
        }
        + removedNodes(.chrome)
    #endif
    #if STATUS_ANNOUNCEMENTS
      let postStatus = statusProjection(
        snapshot, revision, moved: movedChildren + movedRoots,
        entries: navChanged ? Array(entryNodes) : [],
        inert: inertRoots ?? [])
    #endif
    #if APPEARANCE && SCROLL && VIEWPORT && NAV_CHROME
      if !whole { addTitleFrames(revision, &geometry) }
    #endif
    if !whole { addTextBoxFrames(self, revision, &geometry) }
    #if DEVELOPMENT && COLOUR_SCOPES
      if appliesScopes {
        try snapshot.applyMeasuring(revision, &scopeTraversals)
      } else {
        try snapshot.apply(revision)
      }
    #else
      try snapshot.apply(revision)
    #endif
    snapshot.updateGrid(revision, traitCollection.displayScale, &geometry)
    if geometry.isEmpty && applyTransformOnlyHook(self, revision, revision.header.tables, whole) {
      settleFoldDisplay(self)
      return []
    }
    mountedRoots = newRoots
    entryByNode.removeAll(keepingCapacity: true)
    for entry in snapshot.entries where entry.node != 0 { entryByNode[entry.node] = entry }
    #if NAVIGATION
      retainDepartingLayers(
        removedEntries, replacing: whole ? oldEntries : [], with: snapshot,
        animated: prevAnim && !whole)
    #endif
    retainDepartingDialogLayers(self, replaced: generations, animated: prevAnim && !whole)
    defer { clearDepartingLayers() }
    var touched = Set(revision.presented)
    #if APPEARANCE
      for id in revision.raising + movedChildren
      where (views[id] != nil) != (snapshot.node(id).map(snapshot.tier) == .view) {
        touched.insert(id)
        replaced.append(id)
        geometry.append(id)
        gates.insert(id)
      }
    #endif
    let recycled = detachRecycledViews(recycle)
    generations.forEach { remove($0) }
    if whole { for id in objectIDs where snapshot.node(id) == nil { remove(id) } }
    removed.forEach { remove($0) }
    adoptRecycledViews(recycled)
    let pairedChildSet = recycledPairedChildren(recycle, snapshot)
    #if NAVIGATION
      if navChanged {
        try presentEntries(animatePush: prevAnim && !whole)
        // A retained scroll view can already expose its accessibility elements while still
        // blocking touches. Select gates from the change in coverage before updating views.
        if !whole {
          let changedEntries: [UInt32] = entryNodes.filter {
            snapshot.node($0) != nil && coveredEntries.contains($0) != snapshot.inert($0)
          }
          gates.formUnion(snapshot.subtree(changedEntries))
        }
      }
      syncControllerMargins(self, revision, navChanged)
      #if BACK_GUARDS
        if backGuardsActive { applyBackGuards(revision.entries) }
      #endif
    #endif
    publishShownInputs(snapshot, session)
    noteListPlacementsHook(self, revision)
    addVectorTouched(&touched, revision, snapshot)
    addGlyphTextTouched(&touched, revision)
    for r in revision.removals
    where r.table != SceneTable.node.rawValue && r.table != SceneTable.entry.rawValue {
      touched.insert(UInt32(truncatingIfNeeded: r.key))
    }
    #if SCROLL || NOTES
      let stableTree = !navChanged && !rootsChanged && movedChildren.isEmpty && removed.isEmpty
      translated.subtract(touched)
    #endif
    touched.formUnion(revision.nodes.map(\.node))
    #if APPEARANCE
      if whole { paintOrderNodes.removeAll(keepingCapacity: true) }
      for s in revision.stacking { paintOrderNodes.insert(s.node) }
      let droppedStack = removedNodes(.paintorder)
      droppedStack.forEach { paintOrderNodes.remove($0) }
      removed.forEach { paintOrderNodes.remove($0) }
      reordered += revision.stacking.map(\.node) + droppedStack
    #endif
    prepareHeaderSearch(
      self, snapshot, revision, navChanged || !generations.isEmpty, &touched, &gates, &geometry)
    var ancestors = Set<UInt32>()
    for id in Array(touched) {
      var at = snapshot.parent(id)
      while at >= 0 && ancestors.insert(UInt32(at)).inserted {
        let aid = UInt32(at)
        if !touched.contains(aid), let v = views[aid] {
          if paragraphOwner(self, aid) { touched.insert(aid) }
          let role = snapshot.role(aid)
          #if BUTTON || SELECT_CONTROL
            if v is UIButton { touched.insert(aid) }
          #endif
          if role != .none && role != .list && role != .listitem,
            v.accessibilityLabel != snapshot.name(aid)
          {
            touched.insert(aid)
          }
        }
        at = snapshot.parent(at)
      }
    }
    #if REPORTS
      resetRenewedViews(touched)
    #endif
    #if COLOUR_SCOPES
      // Raster preparation can change the mount list after the scene moves are known.
      let reparented = appliesScopes ? movedChildren : nil
    #endif
    prepareRowRasterApply(
      self, snapshot, &touched, &gates, &geometry, &replaced, &reordered, &movedChildren, removed)
    var readoutRoutes = Set<UInt32>()
    captureFoldPaint(self, enabled: prevAnim && !whole)
    #if COLOUR_SCOPES
      var created: [UInt32] = []
      let trackViews = appliesScopes || trackReadouts || tracksFieldSwaps(self)
    #else
      let trackViews = trackReadouts || tracksFieldSwaps(self)
    #endif
    for id in touched {
      let gated = gates.contains(id)
      #if SCROLL || NOTES
        if stableTree && !gated && translated.contains(id) { continue }
      #endif
      let prev = trackViews ? views[id] : nil
      update(id, skipAccess: gated)
      guard trackViews, views[id] !== prev else { continue }
      finishFieldSwap(self, prev, id, &gates, &geometry, &replaced)
      #if COLOUR_SCOPES
        if appliesScopes && views[id] != nil { created.append(id) }
      #endif
      if trackReadouts, let route = chromeReadoutRoute(self, id, snapshot) {
        readoutRoutes.insert(route)
        gates.insert(id)
      }
    }
    #if NAVIGATION
      var activeEntries = navChanged ? snapshot.entries : []
      #if NATIVE_HINTS
        if activeEntries.contains(where: { $0.presented_stack != 0 }) {
          activeEntries.removeAll { $0.presented_stack == 0 }
        }
      #endif
      let entryGeometry =
        entryRoots + activeEntries.filter { whole || outlets.contains($0.outlet) }.map(\.node)
      geometry += entryGeometry
      let entryScope = switchesTab ? [] : entryGeometry
    #else
      let entryScope: [UInt32] = []
    #endif
    let replacedSet = Set(replaced)
    let frames = whole ? snapshot.all : geometryFrames(geometry, replaced: replacedSet, snapshot)
    if !whole {
      let unpaired =
        pairedChildSet.isEmpty ? replaced : replaced.filter { !pairedChildSet.contains($0) }
      containers.formUnion((unpaired + reordered + entryScope).compactMap(containerID))
    }
    var (ordered, tailOrdered) = (whole ? frames : [UInt32](), [UInt32]())
    var stacked = Set<Int64>()
    #if APPEARANCE
      if whole || !containers.isEmpty {
        stacked = preparePaintOrder(snapshot, changed: whole ? nil : containers)
      }
    #endif
    if !whole && !containers.isEmpty {
      var dirtyDirect = [UInt32: Set<UInt32>]()
      for id in replaced + movedChildren + viewlessReordered {
        var (cur, at) = (id, snapshot.parent(id))
        while at >= 0 {
          if views[UInt32(at)] != nil {
            if containers.contains(at) { dirtyDirect[UInt32(at), default: []].insert(cur) }
            break
          }
          (cur, at) = (UInt32(at), snapshot.parent(at))
        }
      }
      func expand(_ roots: [UInt32], into out: inout [UInt32]) {
        var pending = Array(roots.reversed())
        while let id = pending.popLast() {
          out.append(id)
          if views[id] == nil { pending.append(contentsOf: snapshot.children(id).reversed()) }
        }
      }
      for c in containers {
        guard c >= 0 else {
          expand(newRoots, into: &ordered)
          continue
        }
        let (cid, kids) = (UInt32(c), snapshot.children(UInt32(c)))
        if !stacked.contains(c), let old = oldChildren[cid], !kids.isEmpty {
          let dirty = dirtyDirect[cid] ?? []
          let pos = Dictionary(
            uniqueKeysWithValues: old.enumerated().map { ($0.element, $0.offset) })
          var (k, last, m, next) = (0, -1, kids.count, old.count)
          while k < kids.count && !dirty.contains(kids[k]), let p = pos[kids[k]], p > last {
            (k, last) = (k + 1, p)
          }
          if k == kids.count { continue }
          while m > 0 && !dirty.contains(kids[m - 1]), let p = pos[kids[m - 1]], p < next {
            (m, next) = (m - 1, p)
          }
          if k > 0 && kids.count - k <= m {
            expand(Array(kids[k...]), into: &tailOrdered)
            continue
          }
        }
        expand(kids, into: &ordered)
      }
    }
    let (frameSet, orderSet, tailSet) = (Set(frames), Set(ordered), Set(tailOrdered))
    #if SCROLL || NOTES
      #if VIEWPORT && SCROLL
        var positions: [UInt32: ViewportScrollInsets.Position] = [:]
        var shortened: [UIScrollView] = []
      #endif
      func resizeScroll(_ scroll: UIScrollView, _ id: UInt32, _ size: CGSize) {
        guard scroll.contentSize != size else { return }
        #if VIEWPORT && SCROLL
          if positions[id] == nil, scrollInsets.cover || usesScrollPadding(self) {
            positions[id] = .init(scroll, sameChildren: oldChildren[id] == nil)
          }
        #endif
        scroll.contentSize = size
      }
      preGrowScrollExtents(
        revision.scroll_extents, frameSet: frameSet, scrolls: &scrolls, resize: resizeScroll)
    #endif
    var nativeParentChanged = false
    applyFoldLayout(self, enabled: prevAnim && !whole, frames: frames, replaced: replacedSet) {
      // Only the retained frames join UIKit’s resize. Keep configuration
      // and navigation changes out of the surrounding animation.
      let animateFrames = inheritResize && !whole && !navChanged
      if animateFrames { UIView.setAnimationsEnabled(true) }
      defer { if animateFrames { UIView.setAnimationsEnabled(false) } }
      orderIndex = [:]
      orderKeeps.removeAll(keepingCapacity: true)
      var (lastView, lastLayer) = ([ObjectIdentifier: UIView](), [ObjectIdentifier: CALayer]())
      for id in mountOrder(ordered + tailOrdered + frames)
      where frameSet.contains(id) || orderSet.contains(id) || tailSet.contains(id) {
        let framing = frameSet.contains(id)
        #if SCROLL || NOTES
          let mounting = views[id]
          let previousParent = mounting?.superview
          let port = mounting as? UIScrollView
          #if VIEWPORT && SCROLL
            let oldHeight = framing ? port?.bounds.height : nil
            if framing, let port { recordScrollFrame(id, port, &positions) }
          #endif
          if let port, !(port is UITextView) { scrolls.insert(id) }
          if let scroll = previousParent as? UIScrollView, !(scroll is UITextView) {
            scrolls.insert(UInt32(scroll.tag))
          }
        #endif
        #if NAVIGATION && NATIVE_HINTS
          if !whole && (orderSet.contains(id) || tailSet.contains(id)),
            let outlet = navigation[id]?.view, let parent = outlet.superview
          {
            worked("ordered", id)
            parent.bringSubviewToFront(outlet)
            self.reordered(parent)
            // The navigation controller owns this view. The scene's view index
            // cannot use it to decide which siblings are already in order.
            let key = ObjectIdentifier(parent)
            orderKeeps[key] = []
            lastView[key] = outlet
            lastLayer[key] = outlet.layer
          }
        #endif
        let nativeBefore = views[id].flatMap {
          affectsNativeRootScroll(self, $0) ? $0.superview : nil
        }
        let mountedTarget = mount(
          id, ordering: orderSet.contains(id), tail: tailSet.contains(id),
          framing: framing, lastView: &lastView,
          lastLayer: &lastLayer)
        #if SCROLL && VIEWPORT
          if let oldHeight, let port, !(port is UITextView), port.bounds.height < oldHeight {
            shortened.append(port)
          }
        #endif
        if !nativeParentChanged, let mountedView = views[id],
          affectsNativeRootScroll(self, mountedView),
          mountedView.superview !== nativeBefore
        {
          nativeParentChanged = true
        }
        #if SCROLL && VIEWPORT && NAV_CHROME
          // A reparented group carries its lists without remounting them.
          if !checkScrollRoutes, previousParent !== mountedTarget, let mounting,
            !replacedSet.contains(id), mounting.superview !== previousParent
          {
            checkScrollRoutes = true
          }
        #endif
        #if ACCESSIBILITY_HIDDEN
          worked("hidden-visit", id)
          projectHidden(id, nil)
        #endif
        #if SCROLL || NOTES
          if let scroll = mountedTarget as? UIScrollView, !(scroll is UITextView) {
            scrolls.insert(UInt32(scroll.tag))
          } else if let scroll = scrollAncestor(id) {
            scrolls.insert(scroll)
          }
        #endif
      }
      orderIndex = nil
      orderKeeps.removeAll(keepingCapacity: true)
    }
    #if SCROLL || NOTES
      syncScrollExtents(
        &scrolls, removals: revision.removals, snapshot: snapshot, resize: resizeScroll)
    #endif
    let movedSubtrees = snapshot.subtree(movedChildren)
    #if ACCESSIBILITY_HIDDEN
      if !whole { projectUnmountedHidden() }
      gates.formUnion(movedSubtrees)
    #else
      gates.formUnion(
        movedSubtrees.filter {
          views[$0]?.accessibilityElementsHidden
            != (chromeReadoutInert(self, $0, snapshot) ?? snapshot.inert($0))
        })
    #endif
    #if AUTHORED_INERT
      let (inertNodes, effectiveInert, inputInert) = inertGateProjection(snapshot, inertRoots)
      if !inertNodes.isEmpty { gates.formUnion(inertNodes) }
    #else
      let (inertNodes, effectiveInert, inputInert) = ([UInt32](), snapshot.inert, snapshot.inert)
    #endif
    if whole { gates = Set(snapshot.all) }
    failure?.removeFromSuperview()
    failure = nil
    #if NAVIGATION
      if !navigation.isEmpty {
        let navContainer =
          !containers.isEmpty
          && navigation.values.contains {
            guard let p = $0.view.superview else { return true }
            return containers.contains(p === self ? -1 : Int64(p.tag))
          }
        let needsLayout = navChanged || navContainer || !frameSet.isDisjoint(with: navigation.keys)
        #if ROUTED_PAINT
          let changed = Set(geometry + removed + reordered + fillChanges)
          let affected =
            changed.isEmpty
            ? outlets
            : outlets.union(
              navigationAncestors.compactMap { $0.value.isDisjoint(with: changed) ? nil : $0.key })
          if needsLayout || !affected.isEmpty {
            if whole {
              navigationAncestors.removeAll()
            } else {
              affected.forEach { navigationAncestors[$0] = nil }
            }
            layoutEntries()
          }
        #else
          if needsLayout { layoutEntries() }
        #endif
      }
    #endif
    for id in gates {
      guard let view = views[id], let n = snapshot.node(id) else { continue }
      if nativeSearchField(view) {
        applySearchGate(view, snapshot, n)
        continue
      }
      applyScrollIndicators(view, n)
      worked("gates", id)
      let enabled = !inputInert(id) && n.flags & SceneFlag.disabled == 0
      #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
        if !enabled { cancelFieldChange(id) }
      #endif
      #if HOVER
        let interactive = enabled && acceptsPointerInput(view, n)
      #else
        let interactive = enabled && !isNonInteractiveTextView(view)
      #endif
      if view.isUserInteractionEnabled != interactive {
        view.isUserInteractionEnabled = interactive
      }
      if let control = view as? UIControl, control.isEnabled != enabled {
        control.isEnabled = enabled
      }
      #if FIELD && !HOVER
        if view is UITextField {
          let fieldOn = enabled && n.flags & SceneFlag.editable != 0
          if view.isUserInteractionEnabled != fieldOn { view.isUserInteractionEnabled = fieldOn }
        }
      #endif
      applyTextAreaGate(self, view, enabled: enabled, node: n)
      applyTextSelection(self, id, view, enabled)
      let readoutHidden = chromeReadoutInert(self, id, snapshot)
      let inertValue = readoutHidden ?? effectiveInert(id)
      #if ACCESSIBILITY_HIDDEN
        projectHidden(id, { chromeReadoutInert(self, $0, snapshot) ?? effectiveInert($0) })
      #else
        if inertValue || accessCustom.contains(id) || readoutHidden != nil {
          view.accessibilityElementsHidden = inertValue
        }
      #endif
      syncAccess(view, id, n, snapshot, inert: inertValue)
      vectorAccessibilitySeed(view)
    }
    #if NAV_CHROME
      let coverage =
        whole
        ? Set(views.keys)
        : Set(replaced + revision.covered.map(\.node) + removedNodes(.covered))
      let nativeScrollChanged =
        nativeScrollRemoved || nativeParentChanged
        || (nativeViewType(self) != nil
          && (touched.contains { snapshot.node($0)?.kind == SceneKind.nativeview.rawValue }
            || revision.removals.contains { $0.table == SceneTable.nativeviewdata.rawValue }))
      let chromeChanged =
        navChanged || !replaced.isEmpty || !revision.chrome.isEmpty || nativeScrollChanged
        || revision.removals.contains { $0.table == SceneTable.chrome.rawValue }
      var itemRoutes = removedChromeItemRoutes.union(readoutRoutes)
      for row in revision.chrome_items { itemRoutes.insert(row.route) }
      // A wrapper can change groups without changing any button row.
      if !chromeChanged,
        !reordered.isEmpty || !revision.roles.isEmpty
          || revision.removals.contains(where: { $0.table == SceneTable.authored.rawValue })
      {
        for route in ancestors where entryByNode[route] != nil {
          if let header = chrome(route)?.header, header != 0,
            touched.contains(header) || ancestors.contains(header)
          {
            itemRoutes.insert(route)
          }
        }
      }
      applyNavigationChrome(
        changed: chromeChanged, coverage: coverage, itemRoutes: itemRoutes, gates: gates,
        nodesRemoved: !removed.isEmpty)
      #if SCROLL && VIEWPORT
        for (id, list, position) in barReaders where views[id] === list {
          restoreBarReader(list, position)
        }
      #endif
      #if BUTTON
        refreshChromeItemTints(touched)
      #endif
      if !chromeChanged { refreshChromeTitles(touched) }
      refreshChromeBadges(self, touched, ancestors)
      let titleCoverageChanged = chromeChanged || !coverage.isEmpty
    #else
      let titleCoverageChanged = false
    #endif
    // Selecting the bar's scroll view can supply both native insets. Only
    // add missing clearance after selection, then resolve explicit positions.
    #if VIEWPORT
      let cover = viewportCover
      #if SCROLL
        #if NAV_CHROME
          applyScrollInsets(
            cover: cover, barChanges: insetBarChanges, positions: positions,
            checkRoutes: checkScrollRoutes)
        #else
          applyScrollInsets(cover: cover, barChanges: [], positions: positions)
        #endif
        for scroll in shortened { revealResizedEditor(scroll, in: self) }
      #endif
    #endif
    writes.apply(to: self)
    #if VIEWPORT
      applyViewportFit(cover: cover, revision: revision)
    #endif
    refreshFitDetents(self, geometry)
    applyNativeAppearances(touched, gates)
    applyRadioGroups(
      self, snapshot, whole, removed,
      whole ? gates : touched.union(gates).union(frameSet).union(orderSet).union(tailSet))
    updateDocumentTitle(
      contextChanged: whole || rootsChanged || !reordered.isEmpty || !inertNodes.isEmpty
        || titleCoverageChanged,
      revision: revision)
    #if COLOUR_SCOPES
      if let reparented {
        presentColourScopes(
          revision, mounted: created + replaced + reparented + movedRoots + entryScope)
      }
    #endif
    #if APPEARANCE
      groupedLines.apply(self, snapshot, touched, ancestors)
      let rootChanged =
        newRoots.first.map { touched.contains($0) || frameSet.contains($0) } ?? false
      if rootsChanged || rootChanged { updateViewportGround() }
      #if SCROLL || NOTES
        applySectionHeaders(self, snapshot, scrolls, touched)
      #endif
    #endif
    announceModal()
    #if ALERTS
      dialogues.refresh(
        replaced: Set(generations), reframed: frameSet, animated: prevAnim && !whole)
    #endif
    #if STATUS_ANNOUNCEMENTS
      postStatus(inertNodes)
    #endif
    #if ROUTED_PAINT && OBSERVATION && DEVELOPMENT && !RESIDENT
      observePaintCommit()
    #endif
    syncReorderScene()
    syncTabBarHostHook(self)
    syncArrangements(self, revision)
    flushPendingBeginRefreshingHook(self)
    applyTransformDeltaHook(self, revision)
    syncMotionApplyHook(self, touched.union(gates))
    reapplyMotionTransformsHook(self, revision)
    finishRowRasterApply(self, snapshot)
    #if REPORTS && SCROLL
      recordMountedScrollOrigins(scrolls)
    #endif
    applySystemBars(self, revision)
    return autofocus
  }
  private func geometryFrames(
    _ roots: [UInt32], replaced: Set<UInt32>, _ snapshot: Snapshot
  ) -> [UInt32] {
    var out: [UInt32] = []
    var seen = Set<UInt32>()
    var stack = Array(roots.reversed())
    while let id = stack.popLast() {
      if !seen.insert(id).inserted { continue }
      out.append(id)
      // Moving an existing UIView's frame moves its subviews; recurse only into viewless or replaced nodes.
      if views[id] == nil || replaced.contains(id) {
        stack.append(contentsOf: snapshot.children(id).reversed())
      }
    }
    return out
  }
  func remove(_ id: UInt32) {
    prepareExitMotionHook(self, id)
    #if IMAGES
      #if !(NAVIGATION || ALERTS)
        (views[id] as? SceneImageView)?.cancelImage()
      #endif
      pendingImageSizes.removeValue(forKey: id)
    #endif
    #if FIELD
      #if ALERTS
        adoptedPromptFields.remove(id)
      #endif
      if let input = views[id] as? TextInputView { retireField(id, input) }
    #endif
    #if ACCESSIBILITY
      if let element = accessObjects.removeValue(forKey: id)?.1 {
        containerAccess.remove(ObjectIdentifier(element))
      }
      presentedStates.removeValue(forKey: id)
      liveRegionCadence.removeValue(forKey: id)
    #endif
    accessCustom.remove(id)
    #if NAVIGATION || ALERTS
      let departing = views[id].map { retireNavigationView($0) } ?? false
    #else
      let departing = false
    #endif
    if let view = views[id] {
      containerAccess.remove(ObjectIdentifier(view))
      bindSpringLink(self, view, nil)
      bindDragLink(self, view, nil)
      bindLinkMenu(self, view, nil)
      detachGestureBridge(id)
      retireTextSelection(self, view)
      retireVideo(self, view, keepingDisplay: departing)
      retireNativeView(self, view)
      retireMaterial(self, id, view, keepingDisplay: departing)
      retireBoxShadowHook(self, id)
      retireTransformHook(self, id)
      retireTabBarAccessoryHook(self, id)
      worked("removed", id)
    }
    retireMotionHook(self, id)
    let view = views.removeValue(forKey: id)
    #if REPORTS
      if view is UIScrollView { reports.retire(id) }
    #endif
    if let view { retireRefreshHook(self, id, view, departing) }
    #if SCROLL && VIEWPORT
      retireScrollInset(id, view, keepingDisplay: departing)
    #endif
    retireScrollEdgeHook(self, id, view, departing)
    if let view,
      !nativeSearchField(view) && !departing
        && (chromeOwnsReadoutView(self, id, view) || !poolRemovedView(id, view))
    {
      view.removeFromSuperview()
    }
    #if APPEARANCE
      groupedLines.retire(id, departing)
      if let layer = layers.removeValue(forKey: id) {
        paintCache.removeValue(forKey: ObjectIdentifier(layer))
        if !keepsDepartingAttachment(layer) { poolRemovedLayer(layer) }
      }
      retireBoxShadowHook(self, id)
    #endif
  }
  // UILabel derives its own name only from directly rendered text. A text
  // container can instead take its name from descendants in the scene.
  private func namesItself(_ node: ExactSceneNode, _ snapshot: Snapshot) -> Bool {
    guard node.children_count == 0 else { return false }
    var count = 0
    _ = exact_snapshot_text(snapshot.raw, node.node, &count)
    return count > 0
  }
  private func syncAccess(
    _ view: UIView, _ id: UInt32, _ n: ExactSceneNode, _ s: Snapshot, inert: Bool? = nil
  ) {
    let (role, disabled) = (s.role(id), n.flags & SceneFlag.disabled != 0)
    let hasLabel = exact_snapshot_row(s.raw, SceneTable.label.rawValue, UInt64(id)) != nil
    if !accessCustom.contains(id) && !disabled && !(inert ?? s.inert(id)) && !hasLabel
      && exact_snapshot_row(s.raw, SceneTable.authored.rawValue, UInt64(id)) == nil
      && ((role == .text && view is UILabel && namesItself(n, s))
        || (role == .none && !(view is UILabel) && !(view is UIImageView)
          && !(view is UIProgressView) && !(view is UIActivityIndicatorView)))
    {
      return
    }
    accessCustom.insert(id)
    if hasLabel || !paragraphOwner(self, id) || role == .none {
      view.accessibilityLabel =
        (role == .none || role == .list || role == .listitem) && !hasLabel ? "" : s.name(id)
    } else if view is UIControl {
      nameInlineControl(self, id)
    }
    setSceneTraits(self, view, role.traits(for: n.kind).union(disabled ? .notEnabled : []))
    if !(view is UIImageView) && !isVideoViewHook(self, view) && !isNativeViewHook(self, view) {
      view.isAccessibilityElement = role != .none && role != .list && role != .listitem
    }
    presentAccess(view, id, inert: inert)
    if isSystemPicker(self, view) {
      view.isAccessibilityElement = true
      view.accessibilityTraits.insert(.button)
    }
  }
  func update(_ id: UInt32, skipAccess: Bool = false) {
    guard let snapshot = snapshot, let n = snapshot.node(id) else { return }
    if let editor = views[id], nativeSearchField(editor) {
      editor.accessibilityLabel = snapshot.name(id)
      editor.accessibilityIdentifier = testIdentifier(id)
      controlFace(id)
      return
    }
    worked("updated", id)
    #if APPEARANCE && HOVER
      let tier = n.flags & SceneFlag.nativeHover != 0 ? SceneTier.view : snapshot.tier(n)
    #elseif APPEARANCE
      let tier = snapshot.tier(n)
    #elseif ALERTS
      let tier = n.tier { $0 == .dialog && dialogues.row(id) != nil }
    #else
      let tier = n.tier
    #endif
    switch tier {
    case .nothing:
      remove(id)
    case .layer:
      #if APPEARANCE
        if views[id] != nil { remove(id) }
        let item = layers[id] ?? takePooledLayer() ?? CALayer()
        suppressLayerActions(item)
        layers[id] = item
        frameLayer(item, n.frame)
      #else
        preconditionFailure("UIKit layer tier needs its generated platform projection")
      #endif
    case .view:
      var type: UIView.Type =
        n.flags & SceneFlag.pressable != 0
        ? PlatformControl.self
        : n.flags & SceneFlag.scrolls != 0
          ? PlatformScroll.self
          : (n.kind == SceneKind.box.rawValue ? PlatformBox.self : PlatformLabel.self)
      if n.kind == SceneKind.canvas.rawValue { type = canvasViewType() ?? type }
      if n.kind == SceneKind.video.rawValue { type = videoViewType(self, id) ?? type }
      if n.kind == SceneKind.nativeview.rawValue { type = nativeViewType(self) ?? type }
      if n.kind == SceneKind.text.rawValue { type = tier2TextViewType(id) ?? type }
      type = selectedViewType(self, n) ?? type
      #if ACCESSIBILITY
        type = separatorViewType(self, id, type)
        type = progressType(n) ?? type
        if recreatesOnState(id) { remove(id) }
      #endif
      #if HREFS
        if n.kind == SceneKind.text.rawValue, snapshot.row(id, .href) as ExactSceneHref? != nil {
          type = LinkTextControl.self
        }
      #endif
      #if TYPOGRAPHY
        if n.kind == SceneKind.text.rawValue && type == PlatformLabel.self
          && !needsTypographyDraw(id) && !paragraphOwner(self, id)
        {
          type = PlainTypographyLabel.self
        }
        type = inlineTextType(self, n, type)
        type = textBoxType(self, id, type)
      #endif
      if n.kind == SceneKind.text.rawValue { type = selectableParagraphType(self, id, type) }
      type = foregroundTextType(self, id, type)
      if let held = views[id], Swift.type(of: held) != type { remove(id) }
      #if APPEARANCE
        if layers[id] != nil && views[id] == nil { remove(id) }
      #endif
      let view: UIView
      if let held = views[id] {
        view = held
      } else if let pooled = takePooledView(type) {
        (view, views[id], pooled.tag) = (pooled, pooled, Int(id))
        worked("created", id)
        if let identifier = testIdentifier(id) { view.accessibilityIdentifier = identifier }
      } else {
        view = makeControlView(self, type) ?? type.init()
        if n.flags & SceneFlag.pressable != 0 && !isSystemPicker(self, view) {
          (view as? UIControl)?.addTarget(self, action: #selector(press(_:)), for: .touchUpInside)
        }
        installEditor(self, view)
        #if APPEARANCE
          (view as? SceneScroll)?.host = self
          (view as? SceneBox)?.host = self
          view.isOpaque = false
          if !(view is UILabel) && !(view is UIImageView) && !(view is SceneBox)
            && !(view is SceneScroll)
          {
            view.contentMode = .redraw
          }
        #endif
        #if REPORTS || SNAP
          if !(view is UITextView) { (view as? UIScrollView)?.delegate = self }
        #endif
        if let label = view as? UILabel { (label.numberOfLines, label.textColor) = (0, .label) }
        worked("created", id)
        if let identifier = testIdentifier(id) { view.accessibilityIdentifier = identifier }
        (views[id], view.tag) = (view, Int(id))
      }
      applyViewMargins(self, view, id)
      updateHover(view, n)
      bindSpringLink(self, view, n)
      bindDragLink(self, view, n)
      bindLinkMenu(self, view, n)
      if !skipAccess { syncAccess(view, id, n, snapshot) }
    }
    style(id)
    if let label = views[id] as? UILabel { applyLabel(label, id) }
    applyForegroundBlur(self, id)
    prepareButtonMaterialHook(self, id)
    controlFace(id)
    applyControlFace(self, id, n.kind)
    bindPressFeedback(self, id)
    vectorFace(id)
    hrefFace(id)
    gestureFace(id)
    imageFace(id)
    worldFace(id)
    glyphTextFace(id)
    videoFace(self, id)
    nativeViewFace(self, id)
    materialFace(self, id)
    scrollEdgeFaceHook(self, id)
    refreshFaceHook(self, id)
    #if APPEARANCE
      if let layer = layers[id], views[id] == nil && layer.superlayer == nil { mount(id) }
    #endif
  }
  func placement(_ id: UInt32) -> (UIView, CGRect)? {
    guard let snapshot = snapshot, let n = snapshot.node(id) else { return nil }
    var (at, frame, parent) = (snapshot.parent(id), n.frame, Optional<UIView>.none)
    #if ALERTS
      if let target = dialogues.parent(id) { (parent, frame.origin) = (target, .zero) }
    #endif
    #if NAVIGATION
      func entryPlacement(_ node: UInt32) {
        guard let entry = entryByNode[node], let c = controllers[entry.visit] else { return }
        // The reported root already carries the controller's offset.
        let rect: CGRect = acceptsOwner(self, entry.route) ? .zero : entryContent(entry)
        (parent, frame.origin.x) = (c.view, frame.origin.x + rect.minX)
        frame.origin.y += rect.minY
      }
      if parent == nil { parent = arrangedParent(self, id) ?? resultParent(self, id) }
      if parent == nil { entryPlacement(id) }
    #endif
    var anchor: Int64 = -1
    while parent == nil && at >= 0 {
      if let view = views[UInt32(at)] {
        parent = view
        anchor = at
      } else {
        if let node = snapshot.node(at) {
          frame.origin = CGPoint(
            x: frame.origin.x + CGFloat(node.x), y: frame.origin.y + CGFloat(node.y))
        }
        #if NAVIGATION
          parent = resultParent(self, UInt32(at))
          if parent == nil { entryPlacement(UInt32(at)) }
        #endif
      }
      at = snapshot.parent(at)
    }
    let resolved = parent.map { materialMountTargetHook(self, $0) } ?? self
    var drawn = snapshot.pixelRect(frame, in: anchor)
    // Keep the paragraph offer intact. Rounding a label's width or height
    // down can wrap a word or hide a line that fit during measurement.
    if n.kind == SceneKind.text.rawValue { drawn.size = frame.size }
    return (resolved, drawn)
  }
  private func childPositions<T: AnyObject>(_ children: [T]) -> [ObjectIdentifier: Int] {
    var index = [ObjectIdentifier: Int]()
    for (i, child) in children.enumerated() { index[ObjectIdentifier(child)] = i }
    return index
  }
  private func behind(
    _ item: AnyObject, _ previous: AnyObject?, in container: AnyObject,
    _ children: @autoclosure () -> [AnyObject]
  ) -> Bool {
    let key = ObjectIdentifier(container)
    if orderIndex?[key] == nil { orderIndex?[key] = childPositions(children()) }
    let positions = orderIndex?[key]
    func position(_ child: AnyObject) -> Int? {
      if let positions { return positions[ObjectIdentifier(child)] }
      return children().firstIndex { $0 === child }
    }
    guard let i = position(item) else { return true }
    guard let previous else { return i != 0 }
    return position(previous).map { i <= $0 } ?? true
  }
  private func reordered(_ view: UIView) {
    orderIndex?[ObjectIdentifier(view)] = nil
    orderIndex?[ObjectIdentifier(view.layer)] = nil
  }
  private func keeping(_ target: UIView) -> Set<ObjectIdentifier> {
    let key = ObjectIdentifier(target)
    if let held = orderKeeps[key] { return held }
    let roots = target === self ? mountedRoots : (snapshot?.children(UInt32(target.tag)) ?? [])
    let at = childPositions(target.layer.sublayers ?? [])
    var placed: [(ObjectIdentifier, Int)] = []
    var pending = Array(roots.reversed())
    while let id = pending.popLast() {
      #if APPEARANCE
        if !paintOrderNodes.isEmpty && paintOrderNodes.contains(id) {
          orderKeeps[key] = []
          return []
        }
      #endif
      let view = views[id]
      if view == nil { pending.append(contentsOf: (snapshot?.children(id) ?? []).reversed()) }
      #if APPEARANCE
        let layer = view?.layer ?? layers[id]
      #else
        let layer = view?.layer
      #endif
      if let layer, let i = at[ObjectIdentifier(layer)] {
        placed.append((ObjectIdentifier(layer), i))
      }
    }
    // ends[i] indexes the smallest final position for a subsequence of length i + 1.
    var ends = [Int]()
    var before = [Int](repeating: -1, count: placed.count)
    for (k, (_, p)) in placed.enumerated() {
      var (lo, hi) = (0, ends.count)
      while lo < hi {
        let mid = (lo + hi) / 2
        if placed[ends[mid]].1 < p { lo = mid + 1 } else { hi = mid }
      }
      if lo > 0 { before[k] = ends[lo - 1] }
      if lo == ends.count {
        ends.append(k)
      } else {
        ends[lo] = k
      }
    }
    var keep = Set<ObjectIdentifier>()
    var k = ends.last ?? -1
    while k >= 0 {
      keep.insert(placed[k].0)
      k = before[k]
    }
    orderKeeps[key] = keep
    return keep
  }
  func mount(_ id: UInt32, ordering: Bool = true, framing: Bool = true) {
    var (lv, ll) = ([ObjectIdentifier: UIView](), [ObjectIdentifier: CALayer]())
    _ = mount(
      id, ordering: ordering, tail: false, framing: framing,
      lastView: &lv, lastLayer: &ll)
  }
  @discardableResult func mount(
    _ id: UInt32, ordering: Bool, tail: Bool, framing: Bool,
    lastView: inout [ObjectIdentifier: UIView], lastLayer: inout [ObjectIdentifier: CALayer]
  ) -> UIView? {
    guard let (target, frame) = placement(id) else { return nil }
    let key = ObjectIdentifier(target)
    var moved = false
    if let object = views[id] {
      #if ALERTS && FIELD
        if adoptedPromptFields.contains(id) { return target }
      #endif
      if nativeSearchField(object) { return target }
      if let snapshot, chromeOwnsReadoutView(self, id, object),
        chromeReadoutRoute(self, id, snapshot) != nil
      {
        return target
      }
      if mountTabBarAccessoryHook(self, id, object, frame, framing) { return target }
      let instantFrame = foldInstantFrame(self, id, object, target)
      // Insertion can call the native child's didMoveToWindow synchronously.
      var placed = false
      if framing {
        if instantFrame {
          UIView.performWithoutAnimation { placed = frameNewNativeView(self, object, frame) }
        } else {
          placed = frameNewNativeView(self, object, frame)
        }
      }
      if ordering && !tail {
        let (prev, prevL) = (lastView[key], lastLayer[key])
        let keeps = object.superview === target && orderIndex != nil ? keeping(target) : []
        if !keeps.contains(ObjectIdentifier(object.layer))
          && (!keeps.isEmpty || object.superview !== target
            || behind(object, prev, in: target, target.subviews)
            || (prevL != nil
              && behind(object.layer, prevL, in: target.layer, target.layer.sublayers ?? [])))
        {
          worked("parented", id)
          if let prev {
            target.insertSubview(object, aboveSubview: prev)
          } else {
            target.insertSubview(object, at: 0)
          }
          if let prevL, prevL !== prev?.layer, prevL.superlayer === target.layer {
            target.layer.insertSublayer(object.layer, above: prevL)
          }
          reordered(target)
          moved = true
        }
        (lastView[key], lastLayer[key]) = (object, object.layer)
      } else if tail || object.superview !== target {
        worked("parented", id)
        target.addSubview(object)
        reordered(target)
        moved = true
      }
      if framing { worked("framed", id) }
      if framing && !placed {
        var backing = labelFrame(self, id, object, frame)
        let scale = traitCollection.displayScale
        if object is UILabel, scale > 0 {
          // A fractional backing height resamples the glyph raster even
          // when the label's origin is on a pixel. Never lose a final line.
          backing.size.height = ceil(backing.height * scale) / scale
        }
        var resolved = stripBacking(object, backing)
        #if APPEARANCE && SCROLL && VIEWPORT && NAV_CHROME
          if object is SceneScroll {
            resolved = titleBacking(id, target, resolved)
          }
        #endif
        if instantFrame {
          UIView.performWithoutAnimation {
            cancelFoldAnimations(self, object.layer, verticalOnly: false)
            frameView(object, resolved)
            if object is UIControl || object is UIVisualEffectView {
              (object as? UIButton)?.updateConfiguration()
              object.layoutIfNeeded()
            }
          }
        } else {
          foldFrameView(self, id, object) { frameView(object, resolved) }
        }
      }
      if object is UIScrollView { locateScrollInset(id, under: target) }
    }
    #if APPEARANCE
      if let layer = layers[id] {
        if let view = views[id] {
          if moved || layer.superlayer !== target.layer {
            placeLayer(layer, below: view.layer, in: target.layer)
            reordered(target)
          }
        } else if ordering && !tail {
          let prevL = lastLayer[key]
          let keeps = layer.superlayer === target.layer && orderIndex != nil ? keeping(target) : []
          if !keeps.contains(ObjectIdentifier(layer))
            && (!keeps.isEmpty || layer.superlayer !== target.layer
              || behind(layer, prevL, in: target.layer, target.layer.sublayers ?? []))
          {
            if let prevL, prevL.superlayer === target.layer {
              target.layer.insertSublayer(layer, above: prevL)
            } else {
              target.layer.insertSublayer(layer, at: 0)
            }
            reordered(target)
          }
          lastLayer[key] = layer
        } else if tail || layer.superlayer !== target.layer {
          target.layer.addSublayer(layer)
          reordered(target)
        }
        frameLayer(layer, frame)
      }
      // Updates may precede their parent. At mount all view boundaries
      // are known, including a wrapper that just changed tier or rank.
      if ordering || tail || moved, let snapshot { applyPaintOrder(id, snapshot) }
      mountBoxShadowHook(self, id)
      if framing { syncTransformHook(self, id) }
    #endif
    return target
  }
}
private func prepareRowRasterApply(
  _: some UIView, _: Snapshot, _: inout Set<UInt32>, _: inout Set<UInt32>, _: inout [UInt32],
  _: inout [UInt32], _: inout [UInt32], _: inout [UInt32], _: [UInt32]
) {}
private func finishRowRasterApply(_: some UIView, _: Snapshot) {}
// Opt-in multiline textarea hooks (`LLP 1245.000` S2, `P9`); concrete `Links.swift`
// overloads outrank these only when the plan contains a `textarea`.
private func installEditor(_: some UIView, _: UIView) {}
func applyTextAreaGate(_: some UIView, _: UIView, enabled: Bool, node: ExactSceneNode) {}
private func videoViewType(_: some UIView, _: UInt32) -> UIView.Type? { nil }
private func videoFace(_: some UIView, _: UInt32) {}
private func retireVideo(_: some UIView, _: UIView, keepingDisplay: Bool) {}
private func isVideoViewHook(_: some UIView, _: UIView) -> Bool { false }
private func nativeViewType(_: some UIView) -> UIView.Type? { nil }
private func nativeViewFace(_: some UIView, _: UInt32) {}
private func frameNewNativeView(_: some UIView, _: UIView, _: CGRect) -> Bool { false }
private func retireNativeView(_: some UIView, _: UIView) {}
private func isNativeViewHook(_: some UIView, _: UIView) -> Bool { false }
private func affectsNativeRootScroll(_: some UIView, _: UIView) -> Bool { false }
private func materialFace(_: some UIView, _: UInt32) {}
private func prepareButtonMaterialHook(_: some UIView, _: UInt32) {}
private func materialMountTargetHook(_: some UIView, _ view: UIView) -> UIView { view }
private func retireMaterial(_: some UIView, _: UInt32, _: UIView, keepingDisplay: Bool) {}
private func syncTabBarHostHook(_: some UIView) {}
private func mountTabBarAccessoryHook(_: some UIView, _: UInt32, _: UIView, _: CGRect, _: Bool)
  -> Bool
{ false }
private func retireTabBarAccessoryHook(_: some UIView, _: UInt32) {}
private func nameInlineControl(_: some UIView, _: UInt32) {}
private func inlineTextType(_: some UIView, _: ExactSceneNode, _ type: UIView.Type) -> UIView.Type {
  type
}
private func chromeReadoutsEnabled<T>(_: T) -> Bool { false }
private func chromeOwnsReadoutView<T>(_: T, _: UInt32, _: UIView) -> Bool {
  false
}
private func chromeReadoutRoute<T>(_: T, _: UInt32, _: Snapshot) -> UInt32? {
  nil
}
private func chromeReadoutInert<T>(_: T, _: UInt32, _: Snapshot) -> Bool? { nil }
private func textBoxType(_: some UIView, _: UInt32, _ type: UIView.Type) -> UIView.Type { type }
private func labelFrame(_: some UIView, _: UInt32, _: UIView, _ f: CGRect) -> CGRect { f }
private func addTextBoxFrames(_: some UIView, _: SceneRevision, _: inout [UInt32]) {}
private func paragraphOwner(_: some UIView, _: UInt32) -> Bool { false }
private func retireBoxShadowHook(_: some UIView, _: UInt32) {}
private func mountBoxShadowHook(_: some UIView, _: UInt32) {}
private func selectedViewType<T>(_: T, _: ExactSceneNode) -> UIView.Type? { nil }
private func applyControlFace<T>(_: T, _: UInt32, _: UInt32) {}
private func applyRadioGroups(
  _: some UIView, _: Snapshot, _: Bool, _: [UInt32], _: @autoclosure () -> Set<UInt32>
) {}
private func makeControlView(_: some UIView, _: UIView.Type) -> UIView? { nil }
private func bindPressFeedback(_: some UIView, _: UInt32) {}
@inline(__always) func syncBoxShadowTransformHook<T: UIView>(
  _: T, _: UInt32, _: CATransform3D
) {}
private func applyTransformOnlyHook(_: some UIView, _: SceneRevision, _: UInt64, _: Bool) -> Bool {
  false
}
private func applyTransformDeltaHook(_: some UIView, _: SceneRevision) {}
private func syncTransformHook(_: some UIView, _: UInt32) {}
private func retireTransformHook(_: some UIView, _: UInt32) {}
private func scrollEdgeFaceHook(_: some UIView, _: UInt32) {}
private func noteListPlacementsHook<T: UIView, R>(_: T, _: R) {}
private func retireScrollEdgeHook(_: some UIView, _: UInt32, _: UIView?, _: Bool) {}
@MainActor private func flushPendingBeginRefreshingHook(_: some UIView) {}
private func refreshFaceHook(_: some UIView, _: UInt32) {}
private func retireRefreshHook(_: some UIView, _: UInt32, _: UIView, _: Bool) {}
private func syncMotionApplyHook(_: some UIView, _: Set<UInt32>) {}
@inline(__always) func reapplyMotionTransformsHook<T: UIView>(_: T, _: SceneRevision) {}
private func prepareExitMotionHook(_: some UIView, _: UInt32) {}
private func retireMotionHook(_: some UIView, _: UInt32) {}
private func acceptsOwner(_: some UIView, _: UInt32) -> Bool { false }
private func refreshFitDetents(_: some UIView, _: [UInt32]) {}
@inline(__always) func publishShownInputs<T>(_: T, _: UnsafeMutableRawPointer?) {}
private func retainDepartingDialogLayers(_: some UIView, replaced _: [UInt32], animated _: Bool) {}
private func separatorViewType(_: some UIView, _: UInt32, _ type: UIView.Type) -> UIView.Type {
  type
}
private func selectableParagraphType(_: some UIView, _: UInt32, _ type: UIView.Type) -> UIView.Type
{ type }
private func foregroundTextType(_: some UIView, _: UInt32, _ type: UIView.Type) -> UIView.Type {
  type
}
private func applyForegroundBlur(_: some UIView, _: UInt32) {}
private func applyTextSelection(_: some UIView, _: UInt32, _: UIView, _: Bool) {}
private func retireTextSelection(_: some UIView, _: UIView) {}
private func refreshTextSelection(_: some UIView) {}
private func isSystemPicker(_: some UIView, _: UIView) -> Bool { false }
private func tracksFieldSwaps(_: some UIView) -> Bool { false }
private func finishFieldSwap(
  _: some UIView, _: UIView?, _: UInt32, _: inout Set<UInt32>, _: inout [UInt32], _: inout [UInt32]
) {}
@MainActor @inline(__always)
private func setSceneTraits<T: UIView>(_: T, _ view: UIView, _ traits: UIAccessibilityTraits) {
  view.accessibilityTraits = traits
}
private func stripBacking(_: some UIView, _ frame: CGRect) -> CGRect { frame }
private func syncArrangements(_: some UIView, _: Revision) {}
private func arrangedParent(_: some UIView, _: UInt32) -> UIView? { nil }
private func applySystemBars(_: some UIView, _: Revision) {}
private func syncControllerMargins(_: some UIView, _: Revision, _: Bool) {}
private func applyViewMargins(_: some UIView, _: UIView, _: UInt32) {}
private func revealResizedEditor(_: UIScrollView, in _: some UIView) {}
@MainActor @inline(__always)
private func foldFrameView<T: UIView>(_: T, _: UInt32, _: UIView, _ f: () -> Void) { f() }
@MainActor private func cancelFoldAnimations(_: some UIView, _: CALayer, verticalOnly: Bool) {}
@MainActor private func foldInstantFrame(_: some UIView, _: UInt32, _: UIView, _: UIView) -> Bool {
  false
}
@MainActor private func captureFoldPaint(_: some UIView, enabled: Bool) {}
@MainActor @inline(__always)
private func applyFoldLayout<T: UIView>(
  _: T, enabled: Bool, frames: [UInt32], replaced: Set<UInt32>, layout: () -> Void
) { layout() }

private func resizingWindowOwner(_: some UIView) -> Bool { false }
