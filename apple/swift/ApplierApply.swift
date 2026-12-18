import UIKit

extension SessionView {
  @inline(__always)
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
      var reparented: [UInt32]? = appliesScopes ? [] : nil
      #if DEVELOPMENT
        if appliesScopes {
          scopeTraversals = [0, 0, snapshot.all.count]
          worked("scope-attempt", 0)
        }
      #endif
    #endif
    #if STATUS_ANNOUNCEMENTS
      var statusMoves: [UInt32] = []
    #endif
    #if AUTHORED_INERT && RESIDENT && !CANVAS
      var inertRoots: [UInt32]? = authoredInert == true && !whole ? [] : nil
    #elseif AUTHORED_INERT
      var inertRoots: [UInt32]? = whole ? nil : []
    #elseif STATUS_ANNOUNCEMENTS
      let inertRoots: [UInt32]? = nil
    #endif
    let shapeFlags = viewShapeFlags() | SceneFlag.stickyTopHeader
    for n in revision.nodes {
      let (old, children) = (
        snapshot.node(n.node),
        Array(revision.children[Int(n.children_offset)..<Int(n.children_offset + n.children_count)])
      )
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
      if old == nil || old!.flags != n.flags || old!.kind != n.kind
        || old!.generation != n.generation
      {
        gates.insert(n.node)
      }
      if shape { replaced.append(n.node) }
      if let old, old.generation != n.generation { generations.append(n.node) }
      for child in children where snapshot.parent(child) != Int64(n.node) {
        geometry.append(child)
        movedChildren.append(child)
        #if STATUS_ANNOUNCEMENTS
          statusMoves.append(child)
        #endif
        #if COLOUR_SCOPES
          reparented?.append(child)
        #endif
      }
      let oldKids = snapshot.children(n.node)
      if oldKids != children {
        if views[n.node] != nil {
          oldChildren[n.node] = oldKids
        } else {
          viewlessReordered.append(n.node)
        }
        reordered += oldKids + children
      }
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
      let coveredEntries = Set(entryNodes.filter { snapshot.inert($0) })
      var containers =
        switchesTab
        ? Set<Int64>()
        : Set(
          (entryRoots + entryChanges.map(\.node)).filter { $0 != 0 }.compactMap { placement($0)?.0 }
            .map { $0 === self ? -1 : Int64($0.tag) })
      #if ROUTED_PAINT
        let fillChanges =
          revision.paints.compactMap { p -> UInt32? in
            let old: ExactScenePaint? = snapshot.row(p.node, .paint)
            return old?.background_light == p.background_light
              && old?.background_dark == p.background_dark ? nil : p.node
          }
          + revision.removals.filter { $0.table == SceneTable.paint.rawValue }.map {
            UInt32(truncatingIfNeeded: $0.key)
          }
      #endif
    #else
      var containers = Set<Int64>()
      let (entryNodes, navChanged) = (Set<UInt32>(), false)
    #endif
    let removed = revision.removals.filter { $0.table == SceneTable.node.rawValue }.map {
      UInt32(truncatingIfNeeded: $0.key)
    }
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
    #if NAV_CHROME
      let nativeScrollRemoved =
        nativeViewType(self) != nil
        && removed.contains {
          views[$0].map { affectsNativeRootScroll(self, $0) }
            ?? (snapshot.node($0)?.kind == SceneKind.nativeview.rawValue)
        }
      var removedChromeItemRoutes = Set<UInt32>()
      let trackReadouts = chromeReadoutsEnabled(self)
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
        + revision.removals.compactMap {
          $0.table == SceneTable.chrome.rawValue ? UInt32(truncatingIfNeeded: $0.key) : nil
        }
    #endif
    #if STATUS_ANNOUNCEMENTS
      let postStatus = statusProjection(
        snapshot, revision, moved: statusMoves + movedRoots,
        entries: navChanged ? Array(entryNodes) : [],
        inert: inertRoots ?? [])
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
    #if APPEARANCE
      var tierChanged: [UInt32] = []
      for id in revision.raising + movedChildren
      where (views[id] != nil) != (snapshot.node(id).map(snapshot.tier) == .view) {
        tierChanged.append(id)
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
    var touched = Set(revision.nodes.map(\.node))
    #if APPEARANCE
      touched.formUnion(tierChanged)
    #endif
    touched.formUnion(revision.presented)
    noteListPlacementsHook(self, revision)
    addVectorTouched(&touched, revision, snapshot)
    addGlyphTextTouched(&touched, revision)
    #if APPEARANCE
      if whole { paintOrderNodes.removeAll(keepingCapacity: true) }
      for s in revision.stacking { paintOrderNodes.insert(s.node) }
      let droppedStack = revision.removals.compactMap {
        $0.table == SceneTable.paintorder.rawValue ? UInt32(truncatingIfNeeded: $0.key) : nil
      }
      droppedStack.forEach { paintOrderNodes.remove($0) }
      removed.forEach { paintOrderNodes.remove($0) }
      reordered += revision.stacking.map(\.node) + droppedStack
    #endif
    for r in revision.removals
    where r.table != SceneTable.node.rawValue && r.table != SceneTable.entry.rawValue {
      touched.insert(UInt32(truncatingIfNeeded: r.key))
    }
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
    prepareRowRasterApply(
      self, snapshot, &touched, &gates, &geometry, &replaced, &reordered, &movedChildren, removed)
    var readoutRoutes = Set<UInt32>()
    let watchReadouts = chromeReadoutsEnabled(self)
    captureFoldPaint(self, enabled: prevAnim && !whole)
    #if COLOUR_SCOPES
      var created: [UInt32] = []
      let trackViews = appliesScopes || watchReadouts
    #else
      let trackViews = watchReadouts
    #endif
    for id in touched {
      let prev = trackViews ? views[id] : nil
      update(id, skipAccess: gates.contains(id))
      guard trackViews, views[id] !== prev else { continue }
      #if COLOUR_SCOPES
        if appliesScopes && views[id] != nil { created.append(id) }
      #endif
      if watchReadouts, let route = chromeReadoutRoute(self, id, snapshot) {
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
        navChanged
        ? entryRoots + activeEntries.filter { outlets.contains($0.outlet) || whole }.map(\.node)
        : []
      geometry += entryGeometry
      let entryScope = switchesTab ? [] : entryGeometry
    #else
      let entryScope: [UInt32] = []
    #endif
    let replacedSet = Set(replaced)
    let frames = whole ? snapshot.all : geometryFrames(geometry, replaced: replacedSet, snapshot)
    if !whole {
      let orderChanged =
        pairedChildSet.isEmpty
        ? replaced + reordered + entryScope
        : replaced.filter { !pairedChildSet.contains($0) } + reordered + entryScope
      containers.formUnion(
        orderChanged.compactMap { placement($0)?.0 }.map {
          $0 === self ? -1 : Int64($0.tag)
        })
    }
    var (ordered, tailOrdered) = (whole ? frames : [UInt32](), [UInt32]())
    let skipOrder = false
    var stacked = Set<Int64>()
    #if APPEARANCE
      if whole || !containers.isEmpty {
        stacked = preparePaintOrder(snapshot, changed: whole ? nil : containers)
      }
    #endif
    if !whole && !containers.isEmpty {
      var dirtyDirect = [UInt32: Set<UInt32>]()
      if !skipOrder {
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
          expand(Array(revision.children.prefix(Int(revision.header.roots))), into: &ordered)
          continue
        }
        let (cid, kids) = (UInt32(c), snapshot.children(UInt32(c)))
        if !skipOrder && !stacked.contains(c), let old = oldChildren[cid], !kids.isEmpty {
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
        if scroll.contentSize != size {
          #if VIEWPORT && SCROLL
            if positions[id] == nil {
              if scrollInsets.cover || usesScrollPadding(self) { positions[id] = .init(scroll) }
            }
          #endif
          scroll.contentSize = size
        }
      }
      preGrowScrollExtents(
        revision.scroll_extents, frameSet: frameSet, scrolls: &scrolls, resize: resizeScroll)
    #endif
    var nativeParentChanged = false
    applyFoldLayout(self, enabled: prevAnim && !whole, frames: frames, replaced: replacedSet) {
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
          }
        #endif
        let nativeBefore = views[id].flatMap {
          affectsNativeRootScroll(self, $0) ? $0.superview : nil
        }
        let mountedTarget = mount(
          id, ordering: orderSet.contains(id), tail: tailSet.contains(id),
          framing: framing, skipOrder: skipOrder, lastView: &lastView,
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
        #if ROUTED_PAINT
          let changed = Set(geometry + removed + reordered + fillChanges)
          let affected =
            changed.isEmpty
            ? outlets
            : outlets.union(
              navigationAncestors.compactMap { $0.value.isDisjoint(with: changed) ? nil : $0.key })
          if navChanged || navContainer || !affected.isEmpty
            || !frameSet.isDisjoint(with: navigation.keys)
          {
            if whole {
              navigationAncestors.removeAll()
            } else {
              affected.forEach { navigationAncestors[$0] = nil }
            }
            layoutEntries()
          }
        #else
          if navChanged || navContainer || !frameSet.isDisjoint(with: navigation.keys) {
            layoutEntries()
          }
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
    #if VIEWPORT
      let cover = viewportCover
      #if SCROLL && NAV_CHROME
        applyScrollInsets(
          cover: cover, barChanges: insetBarChanges, positions: positions,
          checkRoutes: checkScrollRoutes)
      #elseif SCROLL
        applyScrollInsets(cover: cover, barChanges: [], positions: positions)
      #endif
      #if SCROLL
        for scroll in shortened { revealResizedEditor(scroll, in: self) }
      #endif
    #endif
    #if NAV_CHROME
      let coverage =
        whole
        ? Set(views.keys)
        : Set(
          replaced + revision.covered.map(\.node)
            + revision.removals.filter { $0.table == SceneTable.covered.rawValue }.map {
              UInt32(truncatingIfNeeded: $0.key)
            })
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
    #if VIEWPORT
      applyViewportFit(cover: cover, revision: revision)
    #endif
    refreshFitDetents(self, geometry)
    applyNativeAppearances(touched, gates)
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
      #if SCROLL || NOTES
        applySectionHeaders(self, snapshot, scrolls, touched)
      #endif
    #endif
    announceModal()
    #if ALERTS
      dialogues.refresh(replaced: Set(generations), animated: prevAnim && !whole)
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
      if let field = views[id] as? UITextField { retireField(id, field) }
      if let view = views[id] { retireTextArea(self, id, view) }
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
        #if NAVIGATION || ALERTS
          if !keepsDepartingAttachment(layer) { poolRemovedLayer(layer) }
        #else
          poolRemovedLayer(layer)
        #endif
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
    let shownTier = textSelectionTier(self, id, tier)
    switch shownTier {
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
      #if IMAGES
        if n.kind == SceneKind.image.rawValue { type = SceneImageView.self }
      #endif
      if n.kind == SceneKind.canvas.rawValue, let canvasType = canvasViewType() {
        type = canvasType
      }
      if n.kind == SceneKind.video.rawValue, let videoType = videoViewType(self) {
        type = videoType
      }
      if n.kind == SceneKind.nativeview.rawValue, let nativeType = nativeViewType(self) {
        type = nativeType
      }
      if n.kind == SceneKind.text.rawValue, let glyphType = tier2TextViewType(id) {
        type = glyphType
      }
      #if VECTORS
        if n.kind == SceneKind.svg.rawValue { type = SceneVectorView.self }
      #endif
      #if FIELD
        if n.kind == SceneKind.field.rawValue {
          if n.flags & SceneFlag.fieldMultiline != 0, let areaType = textAreaViewType(self) {
            type = areaType
          } else {
            type = (views[id] as? UITextField).map { Swift.type(of: $0) } ?? PlatformTextField.self
          }
        }
      #endif
      #if BUTTON
        if n.kind == SceneKind.button.rawValue { type = SceneButton.self }
      #endif
      type = sliderViewType(self, n.kind) ?? type
      if n.kind == SceneKind.file.rawValue, let picker = filePickerType(self) {
        type = picker
      }
      if n.kind == SceneKind.date.rawValue || n.kind == SceneKind.time.rawValue,
        let pickerType = datePickerType(self)
      {
        type = pickerType
      }
      if n.kind == SceneKind.select.rawValue, let selectType = selectViewType(self) {
        type = selectType
      }
      if n.kind == SceneKind.switch.rawValue, let switchType = switchViewType(self) {
        type = switchType
      }
      #if ACCESSIBILITY
        type = separatorViewType(self, id, type)
        if let progress = progressType(n) { type = progress }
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
        if let custom = makeSelectViewHook(self, type) ?? makeSwitchViewHook(self, type) {
          view = custom
        } else {
          #if BUTTON
            view = type == SceneButton.self ? SceneButton(type: .system) : type.init()
            (view as? SceneButton)?.host = self
          #else
            view = type.init()
          #endif
        }
        if n.flags & SceneFlag.pressable != 0 && !isSystemPicker(self, view) {
          (view as? UIControl)?.addTarget(self, action: #selector(press(_:)), for: .touchUpInside)
        }
        #if FIELD
          if let field = view as? UITextField { installField(field) }
          installTextAreaView(self, view)
        #endif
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
    selectFaceHook(self, id)
    sliderFaceHook(self, id)
    switchFaceHook(self, id)
    filePickerFace(self, id)
    datePickerFace(self, id)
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
  private func position(
    _ item: AnyObject, in container: AnyObject, _ children: @autoclosure () -> [AnyObject]
  ) -> Int? {
    guard orderIndex != nil else { return children().firstIndex { $0 === item } }
    let key = ObjectIdentifier(container)
    if orderIndex?[key] == nil {
      var index = [ObjectIdentifier: Int]()
      for (i, child) in children().enumerated() { index[ObjectIdentifier(child)] = i }
      orderIndex?[key] = index
    }
    return orderIndex?[key]?[ObjectIdentifier(item)]
  }
  private func keeping(_ target: UIView) -> Set<ObjectIdentifier> {
    let key = ObjectIdentifier(target)
    if let held = orderKeeps[key] { return held }
    let roots = target === self ? mountedRoots : (snapshot?.children(UInt32(target.tag)) ?? [])
    var at = [ObjectIdentifier: Int]()
    for (i, l) in (target.layer.sublayers ?? []).enumerated() { at[ObjectIdentifier(l)] = i }
    var placed: [(ObjectIdentifier, Int)] = []
    var pending = Array(roots.reversed())
    while let id = pending.popLast() {
      #if APPEARANCE
        if !paintOrderNodes.isEmpty && paintOrderNodes.contains(id) {
          orderKeeps[key] = []
          return []
        }
      #endif
      var layer = views[id]?.layer
      if layer == nil {
        #if APPEARANCE
          layer = layers[id]
        #endif
        pending.append(contentsOf: (snapshot?.children(id) ?? []).reversed())
      }
      if let layer, let i = at[ObjectIdentifier(layer)] {
        placed.append((ObjectIdentifier(layer), i))
      }
    }
    var (tails, ends, before) = ([Int](), [Int](), [Int](repeating: -1, count: placed.count))
    for (k, (_, p)) in placed.enumerated() {
      var (lo, hi) = (0, tails.count)
      while lo < hi {
        let mid = (lo + hi) / 2
        if tails[mid] < p { lo = mid + 1 } else { hi = mid }
      }
      if lo > 0 { before[k] = ends[lo - 1] }
      if lo == tails.count {
        tails.append(p)
        ends.append(k)
      } else {
        (tails[lo], ends[lo]) = (p, k)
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
  private func reordered(_ view: UIView) {
    orderIndex?[ObjectIdentifier(view)] = nil
    orderIndex?[ObjectIdentifier(view.layer)] = nil
  }
  func mount(_ id: UInt32, ordering: Bool = true, framing: Bool = true) {
    var (lv, ll) = ([ObjectIdentifier: UIView](), [ObjectIdentifier: CALayer]())
    _ = mount(
      id, ordering: ordering, tail: false, framing: framing, skipOrder: false,
      lastView: &lv, lastLayer: &ll)
  }
  @discardableResult func mount(
    _ id: UInt32, ordering: Bool, tail: Bool, framing: Bool, skipOrder: Bool,
    lastView: inout [ObjectIdentifier: UIView], lastLayer: inout [ObjectIdentifier: CALayer]
  ) -> UIView? {
    guard let (target, frame) = placement(id) else { return nil }
    let key = ObjectIdentifier(target)
    var moved = false
    func behind(
      _ item: AnyObject, _ prev: AnyObject?, in container: AnyObject,
      _ list: @autoclosure () -> [AnyObject]
    ) -> Bool {
      guard let prev else { return position(item, in: container, list()) != 0 }
      guard let i = position(item, in: container, list()),
        let p = position(prev, in: container, list())
      else { return true }
      return i <= p
    }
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
      if tail && !skipOrder {
        worked("parented", id)
        target.addSubview(object)
        reordered(target)
        moved = true
      } else if ordering && !skipOrder {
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
      } else if object.superview !== target {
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
        let resolved = stripBacking(object, backing)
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
        } else if tail && !skipOrder {
          target.layer.addSublayer(layer)
          reordered(target)
        } else if ordering {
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
        } else if layer.superlayer !== target.layer {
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
@inline(__always)
private func prepareRowRasterApply<T: UIView>(
  _: T, _: Snapshot, _: inout Set<UInt32>, _: inout Set<UInt32>, _: inout [UInt32],
  _: inout [UInt32], _: inout [UInt32], _: inout [UInt32], _: [UInt32]
) {}
@inline(__always) private func finishRowRasterApply<T: UIView>(_: T, _: Snapshot) {}
// Opt-in multiline textarea hooks (`LLP 1245.000` S2, `P9`); concrete `Links.swift`
// overloads outrank these only when the plan contains a `textarea`.
@inline(__always) private func textAreaViewType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always) private func installTextAreaView<T: UIView>(_: T, _: UIView) {}
@inline(__always) private func retireTextArea<T: UIView>(_: T, _: UInt32, _: UIView) {}
@inline(__always)
func applyTextAreaGate<T: UIView>(_: T, _: UIView, enabled: Bool, node: ExactSceneNode) {}
@inline(__always)
private func videoViewType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always)
private func videoFace<T: UIView>(_: T, _: UInt32) {}
@inline(__always)
private func retireVideo<T: UIView>(_: T, _: UIView, keepingDisplay: Bool) {}
@inline(__always)
private func isVideoViewHook<T: UIView>(_: T, _: UIView) -> Bool { false }
@inline(__always)
private func nativeViewType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always)
private func nativeViewFace<T: UIView>(_: T, _: UInt32) {}
@inline(__always)
private func frameNewNativeView<T: UIView>(_: T, _: UIView, _: CGRect) -> Bool { false }
@inline(__always)
private func retireNativeView<T: UIView>(_: T, _: UIView) {}
@inline(__always)
private func isNativeViewHook<T: UIView>(_: T, _: UIView) -> Bool { false }
@inline(__always)
private func affectsNativeRootScroll<T: UIView>(_: T, _: UIView) -> Bool { false }
@inline(__always)
private func materialFace<T: UIView>(_: T, _: UInt32) {}
@inline(__always)
private func prepareButtonMaterialHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always)
private func materialMountTargetHook<T: UIView>(_: T, _ view: UIView) -> UIView { view }
@inline(__always)
private func retireMaterial<T: UIView>(_: T, _: UInt32, _: UIView, keepingDisplay: Bool) {}
@inline(__always) private func syncTabBarHostHook<T: UIView>(_: T) {}
@inline(__always) private func mountTabBarAccessoryHook<T: UIView>(
  _: T, _: UInt32, _: UIView, _: CGRect, _: Bool
) -> Bool { false }
@inline(__always) private func retireTabBarAccessoryHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func nameInlineControl<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func inlineTextType<T: UIView>(
  _: T, _: ExactSceneNode, _ type: UIView.Type
)
  -> UIView.Type
{ type }
@inline(__always) private func chromeReadoutsEnabled<T>(_: T) -> Bool { false }
@inline(__always) private func chromeOwnsReadoutView<T>(_: T, _: UInt32, _: UIView) -> Bool {
  false
}
@inline(__always) private func chromeReadoutRoute<T>(_: T, _: UInt32, _: Snapshot) -> UInt32? {
  nil
}
@inline(__always) private func chromeReadoutInert<T>(_: T, _: UInt32, _: Snapshot) -> Bool? { nil }
@inline(__always) private func textBoxType<T: UIView>(_: T, _: UInt32, _ type: UIView.Type)
  -> UIView.Type
{ type }
@inline(__always) private func labelFrame<T: UIView>(_: T, _: UInt32, _: UIView, _ f: CGRect)
  -> CGRect
{ f }
@inline(__always) private func addTextBoxFrames<T: UIView>(
  _: T, _: SceneRevision, _: inout [UInt32]
) {}
@inline(__always) private func paragraphOwner<T: UIView>(_: T, _: UInt32) -> Bool { false }
@inline(__always) private func retireBoxShadowHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func mountBoxShadowHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func sliderViewType<T>(_: T, _: UInt32) -> UIView.Type? { nil }
@inline(__always) private func sliderFaceHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func filePickerType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always) private func filePickerFace<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func datePickerType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always) private func datePickerFace<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func selectViewType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always) private func makeSelectViewHook<T: UIView>(_: T, _: UIView.Type) -> UIView? {
  nil
}
@inline(__always) private func bindPressFeedback<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func selectFaceHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func switchViewType<T: UIView>(_: T) -> UIView.Type? { nil }
@inline(__always) private func makeSwitchViewHook<T: UIView>(_: T, _: UIView.Type) -> UIView? {
  nil
}
@inline(__always) private func switchFaceHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) func syncBoxShadowTransformHook<T: UIView>(
  _: T, _: UInt32, _: CATransform3D
) {}
@inline(__always) private func applyTransformOnlyHook<T: UIView>(
  _: T, _: SceneRevision, _: UInt64, _: Bool
) -> Bool { false }
@inline(__always) private func applyTransformDeltaHook<T: UIView>(_: T, _: SceneRevision) {}
@inline(__always) private func syncTransformHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func retireTransformHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func scrollEdgeFaceHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func noteListPlacementsHook<T: UIView, R>(_: T, _: R) {}
@inline(__always) private func retireScrollEdgeHook<T: UIView>(
  _: T, _: UInt32, _: UIView?, _: Bool
) {}
@MainActor @inline(__always) private func flushPendingBeginRefreshingHook<T: UIView>(_: T) {}
@inline(__always) private func refreshFaceHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func retireRefreshHook<T: UIView>(
  _: T, _: UInt32, _: UIView, _: Bool
) {}
@inline(__always) private func syncMotionApplyHook<T: UIView>(_: T, _: Set<UInt32>) {}
@inline(__always) func reapplyMotionTransformsHook<T: UIView>(_: T, _: SceneRevision) {}
@inline(__always) private func prepareExitMotionHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func retireMotionHook<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func acceptsOwner<T: UIView>(_: T, _: UInt32) -> Bool { false }
@inline(__always) private func refreshFitDetents<T: UIView>(_: T, _: [UInt32]) {}
@inline(__always) private func publishShownInputs<T>(_: T, _: UnsafeMutableRawPointer?) {}
@inline(__always) private func retainDepartingDialogLayers<T: UIView>(
  _: T, replaced _: [UInt32], animated _: Bool
) {}
@inline(__always) private func separatorViewType<T: UIView>(_: T, _: UInt32, _ type: UIView.Type)
  -> UIView.Type
{ type }
@inline(__always) private func selectableParagraphType<T: UIView>(
  _: T, _: UInt32, _ type: UIView.Type
) -> UIView.Type { type }
@inline(__always) private func foregroundTextType<T: UIView>(_: T, _: UInt32, _ type: UIView.Type)
  -> UIView.Type
{ type }
@inline(__always) private func applyForegroundBlur<T: UIView>(_: T, _: UInt32) {}
@inline(__always) private func textSelectionTier<T: UIView, U>(_: T, _: UInt32, _ tier: U) -> U {
  tier
}
@inline(__always) private func applyTextSelection<T: UIView>(_: T, _: UInt32, _: UIView, _: Bool) {}
@inline(__always) private func retireTextSelection<T: UIView>(_: T, _: UIView) {}
@inline(__always) private func refreshTextSelection<T: UIView>(_: T) {}
@inline(__always) private func isSystemPicker<T: UIView>(_: T, _: UIView) -> Bool { false }
@MainActor @inline(__always)
private func setSceneTraits<T: UIView>(_: T, _ view: UIView, _ traits: UIAccessibilityTraits) {
  view.accessibilityTraits = traits
}
@inline(__always) private func stripBacking<T: UIView>(_: T, _ frame: CGRect) -> CGRect { frame }
@inline(__always) private func syncArrangements<T: UIView>(_: T, _: Revision) {}
@inline(__always) private func arrangedParent<T: UIView>(_: T, _: UInt32) -> UIView? { nil }
@inline(__always) private func applySystemBars<T: UIView>(_: T, _: Revision) {}
@inline(__always) private func syncControllerMargins<T: UIView>(_: T, _: Revision, _: Bool) {}
@inline(__always) private func applyViewMargins<T: UIView>(_: T, _: UIView, _: UInt32) {}
@inline(__always) private func revealResizedEditor<T: UIView>(_: UIScrollView, in _: T) {}
@MainActor @inline(__always)
private func foldFrameView<T: UIView>(_: T, _: UInt32, _: UIView, _ f: () -> Void) { f() }
@MainActor @inline(__always)
private func cancelFoldAnimations<T: UIView>(_: T, _: CALayer, verticalOnly: Bool) {}
@MainActor @inline(__always)
private func foldInstantFrame<T: UIView>(_: T, _: UInt32, _: UIView, _: UIView) -> Bool { false }
@MainActor @inline(__always) private func captureFoldPaint<T: UIView>(_: T, enabled: Bool) {}
@MainActor @inline(__always)
private func applyFoldLayout<T: UIView>(
  _: T, enabled: Bool, frames: [UInt32], replaced: Set<UInt32>, layout: () -> Void
) { layout() }
