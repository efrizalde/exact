package exact.android

import android.graphics.Matrix

internal fun SceneState.hasOpaqueBackground(node: SceneNode, threshold: Int): Boolean =
    (node.bgColor ushr 24) >= threshold || (EXACT_GRADIENTS_ENABLED && gradients.isOpaque(node.id))

/**
 * Whether a later opaque sibling of [id] or of one of its ancestors (or an opaque node
 * within four levels of one) covers the rectangle `[l, t, r, b]` in view dp: a pushed
 * route or a modal drawn over it. Split columns of one outlet never cover each other.
 * Native fields, native views, video overlays, and the accessibility tree share this rule.
 */
internal fun SceneState.coveredByLaterSibling(
    id: Int,
    l: Float,
    t: Float,
    r: Float,
    b: Float,
    transformFor: (Int) -> GestureController.TransformState? = { null },
    viewHeightDp: Float = 0f,
    rootOverride: Int = 0,
    // Inert content still paints over a video, but cannot take accessibility focus.
    forAccessibility: Boolean = false,
    // Underlay hosts that punch holes through the canvas require alpha == 255, opacity >= 1, and
    // zero corner radii before hiding a binding so rounded or translucent overlays never clip pixels.
    strictOpaqueUnrounded: Boolean = false,
    // Interactive underlays skip `pointer-events: none` covers so touches still reach the binding
    // while `ExactCanvasView` paints the opaque overlay above the punch-hole.
    requirePointerOpaque: Boolean = false,
    hiddenReorderRowId: Int = 0,
): Boolean = coveredByLaterSiblingWithScanner(
    id = id,
    l = l,
    t = t,
    r = r,
    b = b,
    transformFor = transformFor,
    viewHeightDp = viewHeightDp,
    rootOverride = rootOverride,
    forAccessibility = forAccessibility,
    strictOpaqueUnrounded = strictOpaqueUnrounded,
    requirePointerOpaque = requirePointerOpaque,
    hiddenReorderRowId = hiddenReorderRowId,
    initialScratchInv = null,
    initialScratchPts = null,
    visitCounter = null,
    scanLater = null,
)

internal fun SceneState.coveredByLaterSiblingWithScanner(
    id: Int,
    l: Float,
    t: Float,
    r: Float,
    b: Float,
    transformFor: (Int) -> GestureController.TransformState?,
    viewHeightDp: Float,
    rootOverride: Int,
    forAccessibility: Boolean,
    strictOpaqueUnrounded: Boolean,
    requirePointerOpaque: Boolean,
    hiddenReorderRowId: Int,
    initialScratchInv: Matrix?,
    initialScratchPts: FloatArray?,
    visitCounter: IntArray?,
    scanLater: (
        (
            parentKey: Int,
            siblings: IntArray,
            childId: Int,
            parentMatrix: Matrix,
            hasActiveModal: Boolean,
            onCandidate: (Int) -> Boolean,
        ) -> Boolean
    )?,
): Boolean {
    val chain = IntArray(MAX_SCENE_DEPTH)
    var depth = 0
    var at = id
    while (at != 0 && depth < MAX_SCENE_DEPTH) {
        chain[depth++] = at
        if (rootOverride != 0 && at == rootOverride) break
        at = nodes[at]?.parentId ?: return false
    }
    val matrices = arrayOfNulls<Matrix>(5)
    val parentMatrix = Matrix()
    var scratchInv: Matrix? = initialScratchInv
    var scratchPts: FloatArray? = initialScratchPts
    var parentAlpha = 1f
    val hasActiveModal = hasActiveModalEntry()
    val topIdx = depth - 1
    if (rootOverride != 0) {
        val rootNode = nodes[rootOverride] ?: return false
        if (chain[topIdx] != rootOverride) return false
        val rootColX = columnOf(rootOverride)?.colX ?: 0f
        parentMatrix.preTranslate(
            -rootNode.shownX - rootColX - transforms.dx(rootNode),
            -rootNode.shownY - transforms.dy(rootNode),
        )
    }
    for (i in topIdx downTo 0) {
        val childId = chain[i]
        val parentKey = if (i == topIdx) 0 else chain[i + 1]
        val siblings = if (i == topIdx) {
            if (rootOverride != 0) intArrayOf(rootOverride) else roots
        } else {
            nodes[parentKey]?.children ?: return false
        }
        val myEntry = entryByNode[childId]
        if (EXACT_NATIVE_VIEWS_ENABLED && scanLater != null) {
            val hit = scanLater(parentKey, siblings, childId, parentMatrix, hasActiveModal) { sib ->
                val sibEntry = entryByNode[sib]
                if (myEntry != null && sibEntry != null &&
                    myEntry.modalGroup == 0 && sibEntry.modalGroup == 0 &&
                    myEntry.outlet != 0 && myEntry.outlet == sibEntry.outlet &&
                    myEntry.column != sibEntry.column
                ) {
                    false
                } else {
                    subtreeCovers(
                        id = sib,
                        matrices = matrices,
                        parentMatrix = parentMatrix,
                        scratchInv = scratchInv ?: Matrix().also { scratchInv = it },
                        scratchPts = scratchPts ?: FloatArray(8).also { scratchPts = it },
                        parentAlpha = if (EXACT_NATIVE_VIEWS_ENABLED && (strictOpaqueUnrounded || forAccessibility)) 1f else parentAlpha,
                        l = l,
                        t = t,
                        r = r,
                        b = b,
                        depth = 0,
                        nonInertDepth = 0,
                        transformFor = transformFor,
                        viewHeightDp = viewHeightDp,
                        hasActiveModal = hasActiveModal,
                        forAccessibility = forAccessibility,
                        strictOpaqueUnrounded = strictOpaqueUnrounded,
                        requirePointerOpaque = requirePointerOpaque,
                        hiddenReorderRowId = hiddenReorderRowId,
                        visitCounter = visitCounter,
                    )
                }
            }
            if (hit) return true
        } else {
            var seen = false
            for (sib in siblings) {
                if (sib == childId) {
                    seen = true
                    continue
                }
                if (!seen) continue
                val sibEntry = entryByNode[sib]
                if (myEntry != null && sibEntry != null &&
                    myEntry.modalGroup == 0 && sibEntry.modalGroup == 0 &&
                    myEntry.outlet != 0 && myEntry.outlet == sibEntry.outlet &&
                    myEntry.column != sibEntry.column
                ) {
                    continue
                }
                if (subtreeCovers(
                        id = sib,
                        matrices = matrices,
                        parentMatrix = parentMatrix,
                        scratchInv = scratchInv ?: Matrix().also { scratchInv = it },
                        scratchPts = scratchPts ?: FloatArray(8).also { scratchPts = it },
                        parentAlpha = if (EXACT_NATIVE_VIEWS_ENABLED && (strictOpaqueUnrounded || forAccessibility)) 1f else parentAlpha,
                        l = l,
                        t = t,
                        r = r,
                        b = b,
                        depth = 0,
                        nonInertDepth = 0,
                        transformFor = transformFor,
                        viewHeightDp = viewHeightDp,
                        hasActiveModal = hasActiveModal,
                        forAccessibility = forAccessibility,
                        strictOpaqueUnrounded = strictOpaqueUnrounded,
                        requirePointerOpaque = requirePointerOpaque,
                        hiddenReorderRowId = hiddenReorderRowId,
                        visitCounter = visitCounter,
                    )
                ) {
                    return true
                }
            }
        }
        val cur = nodes[childId] ?: return false
        val gt = transformFor(childId)
        val curH = gt.heightOr(cur.shownHeight)
        parentAlpha *= cur.opacity * (gt?.opacity ?: 1f)
        if (parentAlpha <= 0f) return false
        parentMatrix.preTranslate(
            cur.shownX + (columnOf(childId)?.colX ?: 0f) + transforms.dx(cur) + (gt?.tx ?: 0f),
            cur.shownY + transforms.dy(cur) + (gt?.ty ?: 0f),
        )
        if (gt != null) {
            if (gt.rotateDeg != 0f) {
                parentMatrix.preRotate(gt.rotateDeg, cur.shownWidth * 0.5f, curH * 0.5f)
            }
            if (gt.scale != 1f) {
                parentMatrix.preScale(gt.scale, gt.scale, cur.shownWidth * 0.5f, curH * 0.5f)
            }
        }
        if (cur.isScrollable && (cur.scrollX != 0f || cur.scrollY != 0f)) {
            parentMatrix.preTranslate(-cur.scrollX, -cur.scrollY)
        }
    }
    return false
}

private fun rectInsideLocalBox(
    matrix: Matrix,
    scratchInv: Matrix,
    pts: FloatArray,
    minX: Float,
    minY: Float,
    maxX: Float,
    maxY: Float,
    l: Float,
    t: Float,
    r: Float,
    b: Float,
    tol: Float,
): Boolean {
    if (!matrix.invert(scratchInv)) return false
    pts[0] = l
    pts[1] = t
    pts[2] = r
    pts[3] = t
    pts[4] = l
    pts[5] = b
    pts[6] = r
    pts[7] = b
    scratchInv.mapPoints(pts)
    for (idx in 0 until 8 step 2) {
        val lx = pts[idx]
        val ly = pts[idx + 1]
        if (lx < minX - tol || ly < minY - tol || lx > maxX + tol || ly > maxY + tol) {
            return false
        }
    }
    return true
}

private fun SceneState.subtreeCovers(
    id: Int,
    matrices: Array<Matrix?>,
    parentMatrix: Matrix,
    scratchInv: Matrix,
    scratchPts: FloatArray,
    parentAlpha: Float,
    l: Float,
    t: Float,
    r: Float,
    b: Float,
    depth: Int,
    nonInertDepth: Int,
    transformFor: (Int) -> GestureController.TransformState?,
    viewHeightDp: Float,
    hasActiveModal: Boolean,
    forAccessibility: Boolean,
    strictOpaqueUnrounded: Boolean,
    requirePointerOpaque: Boolean,
    hiddenReorderRowId: Int,
    visitCounter: IntArray?,
): Boolean {
    if (visitCounter != null && visitCounter.isNotEmpty()) visitCounter[0]++
    if (EXACT_NATIVE_VIEWS_ENABLED && hiddenReorderRowId != 0 && id == hiddenReorderRowId) return false
    val n = nodes[id] ?: return false
    val skipInert = (forAccessibility || requirePointerOpaque) && n.inert
    if (skipInert && !hasActiveModal) return false
    val solid = !skipInert && (!requirePointerOpaque || !n.isPointerNone) && if (strictOpaqueUnrounded) {
        n.kind != KIND_VIDEO &&
            hasOpaqueBackground(n, 255) &&
            n.radiusTL <= 0f &&
            n.radiusTR <= 0f &&
            n.radiusBR <= 0f &&
            n.radiusBL <= 0f
    } else {
        hasOpaqueBackground(n, OPAQUE_ALPHA_THRESHOLD)
    }
    val maxNonInertDepth = if (EXACT_NATIVE_VIEWS_ENABLED && (forAccessibility || strictOpaqueUnrounded)) {
        MAX_SCENE_DEPTH
    } else {
        matrices.lastIndex
    }
    val canDescend = depth < nodes.size && depth < MAX_SCENE_DEPTH && (skipInert || nonInertDepth < maxNonInertDepth)
    if (!solid && (n.children.isEmpty() || !canDescend)) return false
    val gt = transformFor(id)
    if (EXACT_NATIVE_VIEWS_ENABLED && gt != null && gt.scale <= 0f) return false
    val effAlpha = parentAlpha * n.opacity * (gt?.opacity ?: 1f)
    val effH = gt.heightOr(n.shownHeight)
    if (n.isCovered || n.isDialogRoot || effAlpha <= 0f) {
        return false
    }
    val hasArea = n.shownWidth > 0f && effH > 0f
    if (!hasArea && (!EXACT_NATIVE_VIEWS_ENABLED || !canDescend || n.children.isEmpty() || n.isScrollable || n.clipEnabled)) {
        return false
    }
    val column = columnOf(id)
    val nodeMatrix = if (depth < matrices.size) {
        matrices[depth]?.apply { set(parentMatrix) }
            ?: Matrix(parentMatrix).also { matrices[depth] = it }
    } else {
        Matrix(parentMatrix)
    }
    nodeMatrix.preTranslate(
        n.shownX + (column?.colX ?: 0f) + transforms.dx(n) + (gt?.tx ?: 0f),
        n.shownY + transforms.dy(n) + (gt?.ty ?: 0f),
    )
    if (gt != null) {
        if (gt.rotateDeg != 0f) {
            nodeMatrix.preRotate(gt.rotateDeg, n.shownWidth * 0.5f, effH * 0.5f)
        }
        if (gt.scale != 1f) {
            nodeMatrix.preScale(gt.scale, gt.scale, n.shownWidth * 0.5f, effH * 0.5f)
        }
    }
    if (column != null && !rectInsideLocalBox(
            nodeMatrix, scratchInv, scratchPts, 0f, 0f, column.colW, maxOf(effH, viewHeightDp), l, t, r, b, 0f,
        )
    ) {
        return false
    }
    val opacityThreshold = if (strictOpaqueUnrounded) 1.0f else OPAQUE_OPACITY_THRESHOLD
    val containmentTol = if (strictOpaqueUnrounded) 1e-3f else 1f
    if (hasArea && solid && effAlpha >= opacityThreshold &&
        rectInsideLocalBox(nodeMatrix, scratchInv, scratchPts, 0f, 0f, n.shownWidth, effH, l, t, r, b, containmentTol)
    ) {
        var insideRounded = true
        if (EXACT_NATIVE_VIEWS_ENABLED && !strictOpaqueUnrounded) {
            val maxR = minOf(n.shownWidth, effH) * 0.5f
            val rTL = n.radiusTL.coerceIn(0f, maxR)
            val rTR = n.radiusTR.coerceIn(0f, maxR)
            val rBR = n.radiusBR.coerceIn(0f, maxR)
            val rBL = n.radiusBL.coerceIn(0f, maxR)
            if (maxOf(rTL, rTR, rBR, rBL) > 0.5f) {
                for (idx in 0 until 8 step 2) {
                    val lx = scratchPts[idx].coerceIn(0f, n.shownWidth)
                    val ly = scratchPts[idx + 1].coerceIn(0f, effH)
                    if (pointOutsideClosedRoundedCorners(lx, ly, n.shownWidth, effH, rTL, rTR, rBR, rBL)) {
                        insideRounded = false
                        break
                    }
                }
            }
        }
        if (insideRounded) return true
    }
    if (!canDescend) return false
    if (n.isScrollable && (!hasArea || !rectInsideLocalBox(nodeMatrix, scratchInv, scratchPts, 0f, 0f, n.shownWidth, effH, l, t, r, b, 0f))) {
        return false
    }
    if (!n.isScrollable && n.clipEnabled && ((EXACT_NATIVE_VIEWS_ENABLED && (n.clipW <= 0f || n.clipH <= 0f)) || !rectInsideLocalBox(
            nodeMatrix, scratchInv, scratchPts, n.clipX, n.clipY, n.clipX + n.clipW, n.clipY + n.clipH, l, t, r, b, 0f,
        ))
    ) {
        return false
    }
    if (n.isScrollable && (n.scrollX != 0f || n.scrollY != 0f)) {
        nodeMatrix.preTranslate(-n.scrollX, -n.scrollY)
    }
    val nextNonInertDepth = if (skipInert) nonInertDepth else nonInertDepth + 1
    for (c in n.children) {
        if (subtreeCovers(
                id = c,
                matrices = matrices,
                parentMatrix = nodeMatrix,
                scratchInv = scratchInv,
                scratchPts = scratchPts,
                parentAlpha = effAlpha,
                l = l,
                t = t,
                r = r,
                b = b,
                depth = depth + 1,
                nonInertDepth = nextNonInertDepth,
                transformFor = transformFor,
                viewHeightDp = viewHeightDp,
                hasActiveModal = hasActiveModal,
                forAccessibility = forAccessibility,
                strictOpaqueUnrounded = strictOpaqueUnrounded,
                requirePointerOpaque = requirePointerOpaque,
                hiddenReorderRowId = hiddenReorderRowId,
                visitCounter = visitCounter,
            )
        ) {
            return true
        }
    }
    return false
}
