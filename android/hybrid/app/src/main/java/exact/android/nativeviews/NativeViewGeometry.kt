package exact.android

import android.content.Context
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Path
import android.view.accessibility.AccessibilityNodeProvider
import android.widget.FrameLayout
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin

/** Projected layout, clip, transform, interaction, and accessibility state for a `KIND_NATIVE_VIEW` node. */
internal class NativeViewProjection(
    val leftDp: Float,
    val topDp: Float,
    val widthDp: Float,
    val heightDp: Float,
    val visLeft: Float,
    val visTop: Float,
    val visRight: Float,
    val visBottom: Float,
    val localClipLeftDp: Float,
    val localClipTopDp: Float,
    val localClipRightDp: Float,
    val localClipBottomDp: Float,
    val localClipQuadDp: FloatArray? = null,
    val alpha: Float,
    val scale: Float,
    val rotationDeg: Float,
    val isInert: Boolean,
    val isDisabled: Boolean = false,
    val isAxHidden: Boolean = false,
) {
    internal data class TraversalAnchor(
        val afterVirtualId: Int = 0,
        val beforeVirtualId: Int = 0,
        val afterNativeId: Int = 0,
    )

    internal class BackdropLayer(
        val alpha: Float = 1f,
        val color: Int = 0,
        val fullCoverage: Boolean = true,
        val leftDp: Float = 0f,
        val topDp: Float = 0f,
        val rightDp: Float = 0f,
        val bottomDp: Float = 0f,
        val radiiDp: FloatArray? = null,
        val relMatrix: FloatArray? = null,
        val clipRectDp: FloatArray? = null,
        val isClear: Boolean = false,
        val groupChildren: List<BackdropLayer> = emptyList(),
        val clipOut: List<BackdropLayer> = emptyList(),
    ) {
        fun withClipOut(extra: List<BackdropLayer>): BackdropLayer = BackdropLayer(
            alpha = alpha,
            color = color,
            fullCoverage = fullCoverage,
            leftDp = leftDp,
            topDp = topDp,
            rightDp = rightDp,
            bottomDp = bottomDp,
            radiiDp = radiiDp,
            relMatrix = relMatrix,
            clipRectDp = clipRectDp,
            isClear = isClear,
            groupChildren = groupChildren,
            clipOut = if (clipOut.isEmpty()) extra else clipOut + extra,
        )

        fun sameAs(other: BackdropLayer): Boolean =
            alpha == other.alpha &&
                color == other.color &&
                fullCoverage == other.fullCoverage &&
                isClear == other.isClear &&
                leftDp == other.leftDp &&
                topDp == other.topDp &&
                rightDp == other.rightDp &&
                bottomDp == other.bottomDp &&
                (radiiDp === other.radiiDp || (radiiDp != null && other.radiiDp != null && radiiDp.contentEquals(other.radiiDp))) &&
                (relMatrix === other.relMatrix || (relMatrix != null && other.relMatrix != null && relMatrix.contentEquals(other.relMatrix))) &&
                (clipRectDp === other.clipRectDp || (clipRectDp != null && other.clipRectDp != null && clipRectDp.contentEquals(other.clipRectDp))) &&
                groupChildren.size == other.groupChildren.size &&
                groupChildren.indices.all { groupChildren[it].sameAs(other.groupChildren[it]) } &&
                clipOut.size == other.clipOut.size &&
                clipOut.indices.all { clipOut[it].sameAs(other.clipOut[it]) }
    }

    internal class BackdropPlan(
        val layers: List<BackdropLayer> = emptyList(),
        val containerAlpha: Float = 1f,
        val contentAlpha: Float = 1f,
        val needsRootSaveLayer: Boolean = false,
        val finalCutouts: List<BackdropLayer> = emptyList(),
        val canvasPunchExclusions: List<BackdropLayer> = emptyList(),
    ) {
        val layerColors: IntArray
            get() = if (layers.isEmpty()) EMPTY_INT_ARRAY else IntArray(layers.size) { layers[it].color }
        val layerAlphas: FloatArray
            get() = if (layers.isEmpty()) EMPTY_FLOAT_ARRAY else FloatArray(layers.size) { layers[it].alpha }

        companion object {
            val EMPTY_INT_ARRAY = IntArray(0)
            val EMPTY_FLOAT_ARRAY = FloatArray(0)
        }
    }
}


internal const val SCROLL_MASK_X: Int = 1
internal const val SCROLL_MASK_Y: Int = 2

internal fun pointInClipQuad(x: Float, y: Float, quad: FloatArray): Boolean {
    val n = quad.size / 2
    if (n < 3 || quad.size != n * 2) return true
    var hasPos = false
    var hasNeg = false
    for (i in 0 until n) {
        val j = if (i + 1 == n) 0 else i + 1
        val x0 = quad[i * 2]
        val y0 = quad[i * 2 + 1]
        val x1 = quad[j * 2]
        val y1 = quad[j * 2 + 1]
        val cross = (x1 - x0) * (y - y0) - (y1 - y0) * (x - x0)
        if (cross > 1e-3f) hasPos = true else if (cross < -1e-3f) hasNeg = true
        if (hasPos && hasNeg) return false
    }
    return true
}

/** Clip convex 2D polygon [subject] (packed `x0,y0,...`) against a 4-vertex convex [clipQuad]. */
internal fun clipPolygonAgainstQuad(subject: FloatArray, clipQuad: FloatArray): FloatArray {
    if (subject.size < 6 || clipQuad.size != 8) return FloatArray(0)
    var area2 = 0f
    for (i in 0 until 4) {
        val j = (i + 1) and 3
        area2 += clipQuad[i * 2] * clipQuad[j * 2 + 1] - clipQuad[j * 2] * clipQuad[i * 2 + 1]
    }
    if (abs(area2) < 1e-6f) return FloatArray(0)
    val sign = if (area2 > 0f) 1f else -1f
    var cur = subject
    for (e in 0 until 4) {
        val n = cur.size / 2
        if (n < 3) return FloatArray(0)
        val eNext = (e + 1) and 3
        val ax = clipQuad[e * 2]
        val ay = clipQuad[e * 2 + 1]
        val bx = clipQuad[eNext * 2]
        val by = clipQuad[eNext * 2 + 1]
        val dx = bx - ax
        val dy = by - ay
        val out = FloatArray((n + 4) * 2)
        var outLen = 0
        fun emit(px: Float, py: Float) {
            if (outLen >= 2 && abs(out[outLen - 2] - px) < 1e-4f && abs(out[outLen - 1] - py) < 1e-4f) return
            out[outLen++] = px
            out[outLen++] = py
        }
        var sx = cur[(n - 1) * 2]
        var sy = cur[(n - 1) * 2 + 1]
        var sInside = (dx * (sy - ay) - dy * (sx - ax)) * sign >= -1e-4f
        for (i in 0 until n) {
            val px = cur[i * 2]
            val py = cur[i * 2 + 1]
            val pInside = (dx * (py - ay) - dy * (px - ax)) * sign >= -1e-4f
            if (pInside != sInside) {
                val ex = px - sx
                val ey = py - sy
                val denom = dx * ey - dy * ex
                if (abs(denom) > 1e-8f) {
                    val t = ((ax - sx) * dy - (ay - sy) * dx) / (-denom)
                    emit(sx + t * ex, sy + t * ey)
                }
            }
            if (pInside) emit(px, py)
            sx = px
            sy = py
            sInside = pInside
        }
        if (outLen >= 4 && abs(out[0] - out[outLen - 2]) < 1e-4f && abs(out[1] - out[outLen - 1]) < 1e-4f) {
            outLen -= 2
        }
        if (outLen < 6) return FloatArray(0)
        cur = out.copyOf(outLen)
    }
    return cur
}

internal class NativeAffine2D {
    var a: Float = 1f
    var b: Float = 0f
    var c: Float = 0f
    var d: Float = 1f
    var tx: Float = 0f
    var ty: Float = 0f

    fun preTranslate(dx: Float, dy: Float) {
        tx += a * dx + c * dy
        ty += b * dx + d * dy
    }

    fun preScale(sx: Float, sy: Float, px: Float, py: Float) {
        preTranslate(px, py)
        a *= sx
        b *= sx
        c *= sy
        d *= sy
        preTranslate(-px, -py)
    }

    fun preRotate(deg: Float, px: Float, py: Float) {
        preTranslate(px, py)
        val rad = Math.toRadians(deg.toDouble())
        val cs = cos(rad).toFloat()
        val sn = sin(rad).toFloat()
        val na = a * cs + c * sn
        val nb = b * cs + d * sn
        val nc = -a * sn + c * cs
        val nd = -b * sn + d * cs
        a = na
        b = nb
        c = nc
        d = nd
        preTranslate(-px, -py)
    }

    fun mapX(x: Float, y: Float): Float = a * x + c * y + tx
    fun mapY(x: Float, y: Float): Float = b * x + d * y + ty

    fun mapRectBounds(l: Float, t: Float, r: Float, bt: Float, out: FloatArray) {
        val x0 = mapX(l, t)
        val y0 = mapY(l, t)
        val x1 = mapX(r, t)
        val y1 = mapY(r, t)
        val x2 = mapX(l, bt)
        val y2 = mapY(l, bt)
        val x3 = mapX(r, bt)
        val y3 = mapY(r, bt)
        out[0] = min(min(x0, x1), min(x2, x3))
        out[1] = min(min(y0, y1), min(y2, y3))
        out[2] = max(max(x0, x1), max(x2, x3))
        out[3] = max(max(y0, y1), max(y2, y3))
    }

    fun copy(): NativeAffine2D = NativeAffine2D().also {
        it.a = a
        it.b = b
        it.c = c
        it.d = d
        it.tx = tx
        it.ty = ty
    }

    fun setProduct(lhs: NativeAffine2D, rhs: NativeAffine2D) {
        val na = lhs.a * rhs.a + lhs.c * rhs.b
        val nb = lhs.b * rhs.a + lhs.d * rhs.b
        val nc = lhs.a * rhs.c + lhs.c * rhs.d
        val nd = lhs.b * rhs.c + lhs.d * rhs.d
        val ntx = lhs.a * rhs.tx + lhs.c * rhs.ty + lhs.tx
        val nty = lhs.b * rhs.tx + lhs.d * rhs.ty + lhs.ty
        a = na
        b = nb
        c = nc
        d = nd
        tx = ntx
        ty = nty
    }

    fun invertTo(dst: NativeAffine2D): Boolean {
        val det = a * d - b * c
        if (abs(det) < 1e-8f) return false
        val inv = 1f / det
        dst.a = d * inv
        dst.b = -b * inv
        dst.c = -c * inv
        dst.d = a * inv
        dst.tx = -(dst.a * tx + dst.c * ty)
        dst.ty = -(dst.b * tx + dst.d * ty)
        return true
    }
}

/**
 * Resolve effective `(isInert, isDisabled, isAxHidden)` for a live node walking up to [rootOverride].
 * Uses `node.inert` directly (`Snapshot::authored_inert(id)` preserves active-modal escape) and
 * target-level `node.isDisabled` matching `CoreEngine::navigable` / `slot_disabled`; cover-root
 * `isCovered` and `isAxHidden` are walked from ancestors.
 */
internal fun resolveEffectiveHiddenMetadata(
    scene: SceneState,
    node: SceneNode,
    rootOverride: Int = 0,
): Triple<Boolean, Boolean, Boolean> {
    var isInert = node.inert || node.isCovered
    val isDisabled = node.isDisabled
    var isAxHidden = scene.isEffectivelyAxHidden(node.id)
    var pid = if (rootOverride != 0 && node.id == rootOverride) 0 else node.parentId
    var depth = 0
    while (pid != 0 && depth < MAX_SCENE_DEPTH) {
        val p = scene.nodes[pid] ?: break
        if (p.isCovered) isInert = true
        if (p.isAxHidden) isAxHidden = true
        if (rootOverride != 0 && pid == rootOverride) break
        if (p.isDialogRoot) break
        pid = p.parentId
        depth++
    }
    return Triple(isInert, isDisabled, isAxHidden)
}

internal fun resolveEffectiveInertAndDisabledGeometry(
    scene: SceneState,
    node: SceneNode,
    rootOverride: Int = 0,
): Pair<Boolean, Boolean> {
    val (isInert, isDisabled, _) = resolveEffectiveHiddenMetadata(scene, node, rootOverride)
    return isInert to isDisabled
}

/**
 * Punch `PorterDuff.Mode.CLEAR` holes for visible descendant `KIND_NATIVE_VIEW` nodes into the
 * enclosing canvas BEFORE opening a translucent ancestor's `saveLayerAlpha`, matching
 * `ExactVideoHost.punchVideoDescendants` so overlays painted after the native view composite cleanly.
 */
internal fun punchNativeViewDescendantsGeometry(
    canvas: Canvas,
    scene: SceneState,
    container: SceneNode,
    wPx: Float,
    hPx: Float,
    density: Float,
    viewHeightPx: Float,
    hiddenReorderRowId: Int,
    rootOverride: Int,
    transformFor: (Int) -> GestureController.TransformState?,
    ancestorCheck: (Int) -> Boolean,
    isVisible: (Int) -> Boolean,
    punchLeaf: (Canvas, SceneNode, Float, Float) -> Unit,
    depth: Int = 0,
) {
    if (depth >= MAX_SCENE_DEPTH || container.children.isEmpty()) return
    val scSave = canvas.save()
    if (container.isScrollable) {
        canvas.clipRect(0f, 0f, wPx, hPx)
        canvas.translate(
            -(container.scrollX * density).roundToInt().toFloat(),
            -(container.scrollY * density).roundToInt().toFloat(),
        )
    } else if (container.clipEnabled) {
        canvas.clipRect(
            container.clipX * density,
            container.clipY * density,
            (container.clipX + container.clipW) * density,
            (container.clipY + container.clipH) * density,
        )
    }
    for (cid in container.children) {
        val child = scene.nodes[cid] ?: continue
        val excluded = child.isCovered ||
            (child.isDialogRoot && rootOverride != child.id) ||
            child.opacity <= 0f ||
            (hiddenReorderRowId != 0 && child.id == hiddenReorderRowId)
        if (excluded) continue
        val isNative = child.kind == KIND_NATIVE_VIEW
        val isAncestor = ancestorCheck(child.id)
        if (!isNative && !isAncestor) continue
        val cgt = transformFor(child.id)
        if (cgt != null && (cgt.opacity <= 0f || cgt.scale <= 0f)) continue
        val colEntry = scene.columnOf(child.id)
        val cxPx = (child.shownX + scene.transforms.dx(child) + (colEntry?.colX ?: 0f)) * density
        val cyPx = (child.shownY + scene.transforms.dy(child)) * density
        val cwPx = child.shownWidth * density
        val cEffH = cgt.heightOr(child.shownHeight)
        val chPx = cEffH * density
        val cSave = canvas.save()
        if (cgt != null && cgt.hasNonIdentity()) {
            canvas.translate(cxPx + cgt.tx * density, cyPx + cgt.ty * density)
            if (cgt.rotateDeg != 0f) canvas.rotate(cgt.rotateDeg, cwPx * 0.5f, chPx * 0.5f)
            if (cgt.scale != 1f) canvas.scale(cgt.scale, cgt.scale, cwPx * 0.5f, chPx * 0.5f)
        } else {
            canvas.translate(cxPx, cyPx)
        }
        if (colEntry != null && colEntry.colW > 0f) {
            canvas.clipRect(0f, 0f, colEntry.colW * density, chPx.coerceAtLeast(viewHeightPx))
        }
        if (isNative && isVisible(child.id) && cwPx > 0f && chPx > 0f) punchLeaf(canvas, child, cwPx, chPx)
        if (isAncestor) {
            punchNativeViewDescendantsGeometry(
                canvas = canvas,
                scene = scene,
                container = child,
                wPx = cwPx,
                hPx = chPx,
                density = density,
                viewHeightPx = viewHeightPx,
                hiddenReorderRowId = hiddenReorderRowId,
                rootOverride = rootOverride,
                transformFor = transformFor,
                ancestorCheck = ancestorCheck,
                isVisible = isVisible,
                punchLeaf = punchLeaf,
                depth = depth + 1,
            )
        }
        canvas.restoreToCount(cSave)
    }
    canvas.restoreToCount(scSave)
}

/**
 * Return the scrollable axes bitmask (`SCROLL_MASK_X` / `SCROLL_MASK_Y`) of ancestors of [nodeId],
 * respecting `touch-action` (`node.motion?.touch`: 1 = none, 2 = pan-x, 3 = pan-y) along the chain
 * from [nodeId] upward (matching `CanvasHitResult.include`).
 */
internal fun scrollableAncestorAxes(scene: SceneState, nodeId: Int, rootOverride: Int = 0): Int {
    val node = scene.nodes[nodeId] ?: return 0
    var allowed = SCROLL_MASK_X or SCROLL_MASK_Y
    fun applyTouchAction(touch: Int) {
        allowed = when (touch) {
            1 -> 0
            2 -> allowed and SCROLL_MASK_X
            3 -> allowed and SCROLL_MASK_Y
            else -> allowed
        }
    }
    applyTouchAction(node.motion?.touch ?: 0)
    if (allowed == 0) return 0
    var pid = if (rootOverride != 0 && nodeId == rootOverride) 0 else node.parentId
    var axes = 0
    var depth = 0
    while (pid != 0 && depth < MAX_SCENE_DEPTH && allowed != 0) {
        val p = scene.nodes[pid] ?: break
        applyTouchAction(p.motion?.touch ?: 0)
        if (p.canScrollX && (allowed and SCROLL_MASK_X) != 0) axes = axes or SCROLL_MASK_X
        if (p.canScrollY && (allowed and SCROLL_MASK_Y) != 0) axes = axes or SCROLL_MASK_Y
        if (axes == allowed) break
        if (rootOverride != 0 && pid == rootOverride) break
        if (p.isDialogRoot) break
        pid = p.parentId
        depth++
    }
    return axes
}

/**
 * Decide whether a drag exceeding [touchSlop] on a native-view child should cancel the child and
 * hand off to an enclosing scrollable Contract container on `ExactCanvasView`. Native views that
 * own drags (maps, sliders, nested scrollers) call `requestDisallowInterceptTouchEvent(true)`.
 */
internal fun shouldHandoffToAncestorScroll(
    axes: Int,
    dxPx: Float,
    dyPx: Float,
    touchSlopPx: Float,
    childDisallowedIntercept: Boolean,
): Boolean {
    if (axes == 0 || childDisallowedIntercept) return false
    val adx = abs(dxPx)
    val ady = abs(dyPx)
    val vert = (axes and SCROLL_MASK_Y) != 0 && ady > touchSlopPx && ady >= adx
    val horiz = (axes and SCROLL_MASK_X) != 0 && adx > touchSlopPx && adx >= ady
    return vert || horiz
}

/** Return whether [id] is a live `KIND_NATIVE_VIEW` inside [rootOverride]'s subtree. */
internal fun belongsToRootSubtreeGeometry(scene: SceneState, id: Int, rootOverride: Int = 0): Boolean {
    val node = scene.nodes[id] ?: return false
    if (node.kind != KIND_NATIVE_VIEW) return false
    if (rootOverride != 0 && id == rootOverride) return true
    if (rootOverride == 0 && node.isDialogRoot) return false
    var pid = node.parentId
    var depth = 0
    while (pid != 0 && depth < MAX_SCENE_DEPTH) {
        val p = scene.nodes[pid] ?: return false
        if (rootOverride != 0 && pid == rootOverride) return true
        if (p.isDialogRoot) return false
        pid = p.parentId
        depth++
    }
    return rootOverride == 0
}

internal fun computeNativeViewAncestorsGeometry(scene: SceneState, nativeIds: Set<Int>): Set<Int> {
    if (nativeIds.isEmpty()) return emptySet()
    val out = HashSet<Int>(nativeIds.size * 4)
    for (id in nativeIds) {
        var pid = scene.nodes[id]?.parentId ?: 0
        var depth = 0
        while (pid != 0 && depth < MAX_SCENE_DEPTH) {
            if (!out.add(pid)) break
            pid = scene.nodes[pid]?.parentId ?: 0
            depth++
        }
    }
    return out
}

internal fun computeScopedNativeViewAncestors(
    scene: SceneState,
    nativeIds: Collection<Int>,
    rootOverride: Int = 0,
): HashSet<Int> {
    val out = HashSet<Int>(nativeIds.size.coerceAtLeast(1) * 4)
    for (id in nativeIds) {
        if (!belongsToRootSubtreeGeometry(scene, id, rootOverride)) continue
        var pid = scene.nodes[id]?.parentId ?: 0
        var depth = 0
        while (pid != 0 && depth < MAX_SCENE_DEPTH) {
            val p = scene.nodes[pid] ?: break
            if (rootOverride == 0 && p.isDialogRoot) break
            if (!out.add(pid)) break
            if (rootOverride != 0 && pid == rootOverride) break
            pid = p.parentId
            depth++
        }
    }
    return out
}

internal fun collectNativeViewPaintOrderGeometry(
    scene: SceneState,
    nativeIds: Set<Int>,
    ancestors: Set<Int>,
    out: MutableList<Int>,
    rootOverride: Int = 0,
    hiddenReorderRowId: Int = 0,
): Int {
    if (nativeIds.isEmpty()) return 0
    var stackIds = IntArray(64)
    var stackDepths = IntArray(64)
    var sp = 0
    var visited = 0
    fun push(id: Int, depth: Int) {
        if (sp == stackIds.size) {
            stackIds = stackIds.copyOf(stackIds.size * 2)
            stackDepths = stackDepths.copyOf(stackDepths.size * 2)
        }
        stackIds[sp] = id
        stackDepths[sp] = depth
        sp++
    }
    if (rootOverride != 0) {
        push(rootOverride, 0)
    } else {
        for (i in scene.roots.size - 1 downTo 0) {
            push(scene.roots[i], 0)
        }
    }
    while (sp > 0) {
        sp--
        val id = stackIds[sp]
        val depth = stackDepths[sp]
        if (depth > MAX_SCENE_DEPTH) continue
        val n = scene.nodes[id] ?: continue
        val excluded = n.isCovered ||
            (n.isDialogRoot && rootOverride != id) ||
            n.opacity <= 0f ||
            (hiddenReorderRowId != 0 && id == hiddenReorderRowId)
        if (excluded) continue
        visited++
        if (n.kind == KIND_NATIVE_VIEW && nativeIds.contains(id)) {
            out.add(id)
        }
        if (!ancestors.contains(id)) continue
        val kids = n.children
        for (i in kids.size - 1 downTo 0) {
            val cid = kids[i]
            if (nativeIds.contains(cid) || ancestors.contains(cid)) {
                push(cid, depth + 1)
            }
        }
    }
    return visited
}

/**
 * Project a `KIND_NATIVE_VIEW` node through ancestor transforms, center pivots, scroll offsets,
 * and clips matching `ExactCanvasView`. Uses `node.inert` directly from `Snapshot::authored_inert(id)`
 * so active modal sheets escape authored inert ancestors; cover-root `isCovered` returns `null`.
 */
internal fun projectNativeViewGeometryCore(
    scene: SceneState,
    node: SceneNode,
    rootOverride: Int = 0,
    hiddenReorderRowId: Int = 0,
    viewHeightDp: Float = 0f,
    viewWidthDp: Float = 0f,
    transformFor: (Int) -> GestureController.TransformState? = { null },
): NativeViewProjection? {
    val unprojectable = node.kind != KIND_NATIVE_VIEW ||
        node.isCovered ||
        (node.isDialogRoot && rootOverride != node.id) ||
        (hiddenReorderRowId != 0 && node.id == hiddenReorderRowId) ||
        node.opacity <= 0f ||
        node.shownWidth <= 0f
    if (unprojectable) return null

    val gtSelf = transformFor(node.id)
    val effH = gtSelf.heightOr(node.shownHeight)
    if (effH <= 0f) return null
    var effAlpha = node.opacity * (gtSelf?.opacity ?: 1f)
    if (effAlpha <= 0f) return null
    val isInert = node.inert
    val isDisabled = node.isDisabled
    var isAxHidden = scene.isEffectivelyAxHidden(node.id)

    val chain = IntArray(MAX_SCENE_DEPTH)
    var depth = 0
    var matchedOverride = rootOverride == 0 || node.id == rootOverride
    var pid = if (rootOverride != 0 && node.id == rootOverride) 0 else node.parentId
    while (pid != 0 && depth < MAX_SCENE_DEPTH) {
        val p = scene.nodes[pid] ?: return null
        if (p.isCovered || p.opacity <= 0f || (hiddenReorderRowId != 0 && pid == hiddenReorderRowId)) return null
        if (rootOverride != 0 && pid == rootOverride) {
            val pgt = transformFor(pid)
            effAlpha *= p.opacity * (pgt?.opacity ?: 1f)
            if (effAlpha <= 0f) return null
            if (p.isAxHidden) isAxHidden = true
            chain[depth++] = pid
            matchedOverride = true
            break
        }
        if (p.isDialogRoot) return null
        val pgt = transformFor(pid)
        effAlpha *= p.opacity * (pgt?.opacity ?: 1f)
        if (effAlpha <= 0f) return null
        if (p.isAxHidden) isAxHidden = true
        chain[depth++] = pid
        pid = p.parentId
    }
    if (!matchedOverride) return null

    val m = NativeAffine2D()
    var anyRotate = abs(gtSelf?.rotateDeg ?: 0f) > 0.01f
    if (!anyRotate) {
        for (i in 0 until depth) {
            if (abs(transformFor(chain[i])?.rotateDeg ?: 0f) > 0.01f) {
                anyRotate = true
                break
            }
        }
    }
    var effRotate = 0f
    var clipLeft = Float.NEGATIVE_INFINITY
    var clipTop = Float.NEGATIVE_INFINITY
    var clipRight = Float.POSITIVE_INFINITY
    var clipBottom = Float.POSITIVE_INFINITY
    val bounds = FloatArray(4)
    val hostClipQuads: ArrayList<FloatArray>? = if (anyRotate) ArrayList(4) else null
    fun addClipRect(l: Float, t: Float, r: Float, bt: Float) {
        if (hostClipQuads != null) {
            hostClipQuads.add(
                floatArrayOf(
                    m.mapX(l, t), m.mapY(l, t),
                    m.mapX(r, t), m.mapY(r, t),
                    m.mapX(r, bt), m.mapY(r, bt),
                    m.mapX(l, bt), m.mapY(l, bt),
                ),
            )
        }
        m.mapRectBounds(l, t, r, bt, bounds)
        clipLeft = max(clipLeft, bounds[0])
        clipRight = min(clipRight, bounds[2])
        clipTop = max(clipTop, bounds[1])
        clipBottom = min(clipBottom, bounds[3])
    }
    if (viewWidthDp > 0f && viewHeightDp > 0f) {
        addClipRect(0f, 0f, viewWidthDp, viewHeightDp)
    }

    for (i in depth - 1 downTo 0) {
        val aid = chain[i]
        val p = scene.nodes[aid] ?: return null
        val pgt = transformFor(aid)
        if (pgt != null && pgt.scale <= 0f) return null
        val col = scene.columnOf(aid)
        val pH = pgt.heightOr(p.shownHeight)
        val isOverrideRoot = rootOverride != 0 && aid == rootOverride
        val baseX = if (isOverrideRoot) 0f else p.shownX + scene.transforms.dx(p) + (col?.colX ?: 0f)
        val baseY = if (isOverrideRoot) 0f else p.shownY + scene.transforms.dy(p)
        m.preTranslate(baseX + (pgt?.tx ?: 0f), baseY + (pgt?.ty ?: 0f))
        if (pgt != null && pgt.hasNonIdentity()) {
            if (pgt.rotateDeg != 0f) {
                m.preRotate(pgt.rotateDeg, p.shownWidth * 0.5f, pH * 0.5f)
                effRotate += pgt.rotateDeg
            }
            if (pgt.scale != 1f) {
                m.preScale(pgt.scale, pgt.scale, p.shownWidth * 0.5f, pH * 0.5f)
            }
        }
        if (!isOverrideRoot && col != null && col.colW > 0f) {
            addClipRect(0f, 0f, col.colW, max(pH, viewHeightDp))
        }
        if (p.isScrollable) {
            addClipRect(0f, 0f, p.shownWidth, pH)
            m.preTranslate(-p.scrollX, -p.scrollY)
        } else if (p.clipEnabled) {
            addClipRect(p.clipX, p.clipY, p.clipX + p.clipW, p.clipY + p.clipH)
        }
    }

    val selfCol = scene.columnOf(node.id)
    if (gtSelf != null && gtSelf.scale <= 0f) return null
    val selfX = if (rootOverride != 0 && node.id == rootOverride) 0f else node.shownX + scene.transforms.dx(node) + (selfCol?.colX ?: 0f)
    val selfY = if (rootOverride != 0 && node.id == rootOverride) 0f else node.shownY + scene.transforms.dy(node)
    m.preTranslate(selfX + (gtSelf?.tx ?: 0f), selfY + (gtSelf?.ty ?: 0f))
    if (gtSelf != null && gtSelf.hasNonIdentity()) {
        if (gtSelf.rotateDeg != 0f) {
            m.preRotate(gtSelf.rotateDeg, node.shownWidth * 0.5f, effH * 0.5f)
            effRotate += gtSelf.rotateDeg
        }
        if (gtSelf.scale != 1f) {
            m.preScale(gtSelf.scale, gtSelf.scale, node.shownWidth * 0.5f, effH * 0.5f)
        }
    }
    if (rootOverride == 0 && selfCol != null && selfCol.colW > 0f) {
        addClipRect(0f, 0f, selfCol.colW, max(effH, viewHeightDp))
    }

    val centerX = m.mapX(node.shownWidth * 0.5f, effH * 0.5f)
    val centerY = m.mapY(node.shownWidth * 0.5f, effH * 0.5f)
    val effScale = hypot(m.a.toDouble(), m.b.toDouble()).toFloat().coerceAtLeast(0.0001f)
    m.mapRectBounds(0f, 0f, node.shownWidth, effH, bounds)
    var visLeft = max(bounds[0], clipLeft)
    var visTop = max(bounds[1], clipTop)
    var visRight = min(bounds[2], clipRight)
    var visBottom = min(bounds[3], clipBottom)
    if (visRight <= visLeft || visBottom <= visTop) return null

    val leftDp = centerX - node.shownWidth * 0.5f
    val topDp = centerY - effH * 0.5f
    var localClipL = 0f
    var localClipT = 0f
    var localClipR = node.shownWidth
    var localClipB = effH
    var localClipQuad: FloatArray? = null
    if (hostClipQuads != null && hostClipQuads.isNotEmpty()) {
        var poly = floatArrayOf(
            m.mapX(0f, 0f), m.mapY(0f, 0f),
            m.mapX(node.shownWidth, 0f), m.mapY(node.shownWidth, 0f),
            m.mapX(node.shownWidth, effH), m.mapY(node.shownWidth, effH),
            m.mapX(0f, effH), m.mapY(0f, effH),
        )
        for (q in hostClipQuads) {
            poly = clipPolygonAgainstQuad(poly, q)
            if (poly.size < 6) return null
        }
        var pMinX = Float.POSITIVE_INFINITY
        var pMinY = Float.POSITIVE_INFINITY
        var pMaxX = Float.NEGATIVE_INFINITY
        var pMaxY = Float.NEGATIVE_INFINITY
        var idx = 0
        while (idx < poly.size) {
            val px = poly[idx]
            val py = poly[idx + 1]
            if (px < pMinX) pMinX = px
            if (py < pMinY) pMinY = py
            if (px > pMaxX) pMaxX = px
            if (py > pMaxY) pMaxY = py
            idx += 2
        }
        if (pMaxX <= pMinX || pMaxY <= pMinY) return null
        visLeft = pMinX
        visTop = pMinY
        visRight = pMaxX
        visBottom = pMaxY
        val inv = NativeAffine2D()
        if (m.invertTo(inv)) {
            val localPoly = FloatArray(poly.size)
            var clipped = false
            var li = 0
            while (li < poly.size) {
                val lx = inv.mapX(poly[li], poly[li + 1])
                val ly = inv.mapY(poly[li], poly[li + 1])
                localPoly[li] = lx
                localPoly[li + 1] = ly
                if (lx > 0.01f && lx < node.shownWidth - 0.01f || ly > 0.01f && ly < effH - 0.01f) {
                    clipped = true
                }
                li += 2
            }
            if (clipped || poly.size != 8 || pMinX > bounds[0] + 0.01f || pMinY > bounds[1] + 0.01f ||
                pMaxX < bounds[2] - 0.01f || pMaxY < bounds[3] - 0.01f
            ) {
                localClipQuad = localPoly
            }
        }
    } else if (visLeft > bounds[0] + 0.01f || visTop > bounds[1] + 0.01f ||
        visRight < bounds[2] - 0.01f || visBottom < bounds[3] - 0.01f
    ) {
        val inv = NativeAffine2D()
        if (m.invertTo(inv)) {
            val localBounds = FloatArray(4)
            inv.mapRectBounds(visLeft, visTop, visRight, visBottom, localBounds)
            localClipL = localBounds[0].coerceIn(0f, node.shownWidth)
            localClipT = localBounds[1].coerceIn(0f, effH)
            localClipR = localBounds[2].coerceIn(localClipL, node.shownWidth)
            localClipB = localBounds[3].coerceIn(localClipT, effH)
        }
    }

    return NativeViewProjection(
        leftDp = leftDp,
        topDp = topDp,
        widthDp = node.shownWidth,
        heightDp = effH,
        visLeft = visLeft,
        visTop = visTop,
        visRight = visRight,
        visBottom = visBottom,
        localClipLeftDp = localClipL,
        localClipTopDp = localClipT,
        localClipRightDp = localClipR,
        localClipBottomDp = localClipB,
        localClipQuadDp = localClipQuad,
        alpha = effAlpha.coerceIn(0f, 1f),
        scale = effScale,
        rotationDeg = effRotate,
        isInert = isInert,
        isDisabled = isDisabled,
        isAxHidden = isAxHidden,
    )
}

/**
 * Compute unified strictly-negative `View.z` values in scene paint order across all `<video>` and
 * `<native-view>` underlays mounted behind `ExactCanvasView` (`z = 0f`) on one surface so mixed
 * overlapping video and native-view nodes stack in exact scene order. Compiled only when native
 * views are enabled (`P9`).
 */
internal fun computeUnderlayStackZ(
    scene: SceneState,
    rootOverride: Int = 0,
): Map<Int, Float> {
    val ordered = ArrayList<Int>(4)
    val visited = HashSet<Int>(16)
    fun walk(id: Int, allowDialogRoot: Boolean, depth: Int) {
        if (depth >= MAX_SCENE_DEPTH || !visited.add(id)) return
        val n = scene.nodes[id] ?: return
        if (n.isCovered || (n.isDialogRoot && !allowDialogRoot)) return
        if (n.kind == KIND_VIDEO || n.kind == KIND_NATIVE_VIEW) {
            ordered.add(id)
        }
        for (cid in n.children) {
            walk(cid, allowDialogRoot = false, depth = depth + 1)
        }
    }
    if (rootOverride != 0) {
        walk(rootOverride, allowDialogRoot = true, depth = 0)
    } else {
        for (rid in scene.roots) {
            walk(rid, allowDialogRoot = false, depth = 0)
        }
    }
    val count = ordered.size
    if (count == 0) return emptyMap()
    val out = HashMap<Int, Float>(count)
    for (i in 0 until count) {
        out[ordered[i]] = -(count - i).toFloat()
    }
    return out
}

/**
 * Map a parent-relative point `(xPx, yPx)` into a native container's local coordinates by inverting
 * its center-pivoted `scale` and `rotationDeg`, returning `true` when the point lies inside
 * `[0, widthPx) x [0, heightPx)` and passes [isOutsideLocalClip].
 */
internal fun pointHitsNativeContainerBox(
    xPx: Float,
    yPx: Float,
    leftPx: Float,
    topPx: Float,
    widthPx: Float,
    heightPx: Float,
    scale: Float,
    rotationDeg: Float,
    isOutsideLocalClip: (Float, Float) -> Boolean,
): Boolean {
    if (widthPx <= 0f || heightPx <= 0f || scale <= 0f) return false
    val cx = widthPx * 0.5f
    val cy = heightPx * 0.5f
    val dx = xPx - (leftPx + cx)
    val dy = yPx - (topPx + cy)
    val lx: Float
    val ly: Float
    if (scale != 1f || rotationDeg != 0f) {
        val rad = -rotationDeg * (Math.PI / 180.0)
        val c = kotlin.math.cos(rad).toFloat()
        val s = kotlin.math.sin(rad).toFloat()
        lx = (dx * c - dy * s) / scale + cx
        ly = (dx * s + dy * c) / scale + cy
    } else {
        lx = dx + cx
        ly = dy + cy
    }
    if (lx < 0f || lx >= widthPx || ly < 0f || ly >= heightPx) return false
    return !isOutsideLocalClip(lx, ly)
}

/**
 * Compute TalkBack traversal anchors for each visible native view in scene DFS reading order so
 * TalkBack traverses negative-Z native views in exact Contract tree order (`WCAG 1.3.2` / `2.4.3`),
 * filtering canvas virtual neighbors against [exposedCanvasIds] when provided and chaining
 * consecutive visible native views deterministically via `afterNativeId`.
 */
internal fun computeNativeViewTraversalNeighbors(
    scene: SceneState,
    visibleNativeIds: Set<Int>,
    exposedCanvasIds: Set<Int>? = null,
    rootOverride: Int = 0,
    hiddenReorderRowId: Int = 0,
): Map<Int, NativeViewProjection.TraversalAnchor> {
    if (visibleNativeIds.isEmpty()) return emptyMap()
    val hasActiveModal = scene.hasActiveModalEntry()
    val startRoots = if (rootOverride != 0) intArrayOf(rootOverride) else scene.roots
    var stackBuf = IntArray(64)
    var depthBuf = IntArray(64)
    var sp = 0
    fun push(id: Int, depth: Int) {
        if (depth >= MAX_SCENE_DEPTH) return
        if (sp == stackBuf.size) {
            stackBuf = stackBuf.copyOf(stackBuf.size * 2)
            depthBuf = depthBuf.copyOf(depthBuf.size * 2)
        }
        stackBuf[sp] = id
        depthBuf[sp] = depth
        sp++
    }
    for (i in startRoots.size - 1 downTo 0) push(startRoots[i], 0)
    val visited = HashSet<Int>(scene.nodes.size.coerceAtLeast(16))
    val afterVirtualMap = HashMap<Int, Int>(visibleNativeIds.size * 2)
    val afterNativeMap = HashMap<Int, Int>(visibleNativeIds.size * 2)
    val beforeVirtualMap = HashMap<Int, Int>(visibleNativeIds.size * 2)
    val waitingForNext = ArrayList<Int>(visibleNativeIds.size)
    var lastCanvasVirtual = 0
    var lastNative = 0
    while (sp > 0) {
        val id = stackBuf[--sp]
        val d = depthBuf[sp]
        if (!visited.add(id)) continue
        val node = scene.nodes[id] ?: continue
        val allowDialog = rootOverride != 0 && id == rootOverride
        if (node.isCovered || (node.isDialogRoot && !allowDialog) || node.isAxHidden ||
            node.id == hiddenReorderRowId || node.opacity <= 0f
        ) {
            continue
        }
        if (node.inert && !hasActiveModal) continue
        if (!node.inert && visibleNativeIds.contains(id)) {
            afterVirtualMap[id] = lastCanvasVirtual
            if (lastNative != 0) {
                afterNativeMap[id] = lastNative
            }
            waitingForNext.add(id)
            lastNative = id
        } else if (!node.inert && CanvasAccessibility.isExposableNode(node) &&
            (exposedCanvasIds == null || exposedCanvasIds.contains(id))
        ) {
            if (waitingForNext.isNotEmpty()) {
                val first = waitingForNext[0]
                val last = waitingForNext[waitingForNext.size - 1]
                if ((afterVirtualMap[first] ?: 0) == 0 && (afterNativeMap[first] ?: 0) == 0) {
                    beforeVirtualMap[first] = id
                }
                beforeVirtualMap[last] = id
                waitingForNext.clear()
            }
            lastCanvasVirtual = id
            lastNative = 0
        }
        val children = node.children
        for (i in children.size - 1 downTo 0) push(children[i], d + 1)
    }
    val out = HashMap<Int, NativeViewProjection.TraversalAnchor>(visibleNativeIds.size * 2)
    for (id in visibleNativeIds) {
        out[id] = NativeViewProjection.TraversalAnchor(
            afterVirtualId = afterVirtualMap[id] ?: 0,
            beforeVirtualId = beforeVirtualMap[id] ?: 0,
            afterNativeId = afterNativeMap[id] ?: 0,
        )
    }
    return out
}

internal data class NativeContainerAxMode(
    val useDisabledProxy: Boolean,
    val containerImportantForAx: Int,
    val allowExploreHoverWhenDisabled: Boolean,
    val hideAccessibilityHover: Boolean,
)

/**
 * Pure container accessibility-mode resolver shared by [ExactNativeViewHost] and JVM tests.
 * A hidden binding (`isHidden == true`) always stays `IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS`
 * with disabled-proxy hover interception off so Step 3 hidden updates/recreations never re-expose
 * offscreen or covered native views to TalkBack.
 */
internal fun resolveNativeContainerAxMode(
    isHidden: Boolean,
    isInert: Boolean,
    isAxHidden: Boolean,
    isDisabled: Boolean,
    hasBypassedProvider: Boolean,
    hasMountedView: Boolean,
): NativeContainerAxMode {
    val effectiveHideAx = isHidden || isInert || isAxHidden
    if (isDisabled && !effectiveHideAx && hasBypassedProvider && hasMountedView) {
        return NativeContainerAxMode(
            useDisabledProxy = true,
            containerImportantForAx = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_YES,
            allowExploreHoverWhenDisabled = true,
            hideAccessibilityHover = false,
        )
    }
    return NativeContainerAxMode(
        useDisabledProxy = false,
        containerImportantForAx = if (effectiveHideAx) {
            android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        } else {
            android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO
        },
        allowExploreHoverWhenDisabled = isDisabled && !effectiveHideAx,
        hideAccessibilityHover = effectiveHideAx,
    )
}

private val SAFE_NATIVE_VIEW_HOST_DIAGNOSTICS = setOf(
    "ExactNativeFactory.firstFrame is not supported on Android",
    "Intrinsic size must be finite and positive",
    "ExactNativeFactory returned a View already mounted by another native view",
    "ExactNativeFactory returned an ExactNativeInstance already mounted by another native view",
    "ExactModule.call is not implemented",
    "ExactModuleContext.after delay must be finite",
    "malformed native view props JSON",
)

internal typealias NativeViewHostSlot = ExactNativeViewHost

internal fun createNativeViewHostSlot(
    context: Context,
    packageName: String,
    rootLayout: FrameLayout,
    scene: SceneState,
    canvasView: ExactCanvasView,
    onNativeEvent: (Long, Int, Int, Int, String) -> Unit,
    onHardResetSheets: () -> Unit,
): NativeViewHostSlot = ExactNativeViewHost(
    context = context,
    packageName = packageName,
    rootLayout = rootLayout,
    scene = scene,
    canvasView = canvasView,
    onNativeEvent = onNativeEvent,
    onHardResetSheets = onHardResetSheets,
)

internal fun NativeViewHostSlot.createSheetNativeViewHostSlot(
    sheetCard: FrameLayout,
    sheetCanvas: ExactCanvasView,
): NativeViewHostSlot = createSheetHost(sheetCard, sheetCanvas)

internal fun NativeViewHostSlot.syncNativeViewHost(failClosed: Boolean = false) = sync(failClosed)

internal fun NativeViewHostSlot.resetAllNativeViews() = resetAll()

internal fun NativeViewHostSlot.onPauseNativeViewHost() = onPause()

internal fun NativeViewHostSlot.onResumeNativeViewHost() = onResume()

internal fun NativeViewHostSlot.onDestroyNativeViewHost() = onDestroy()

internal fun NativeViewHostSlot.flushPendingNativeViewEvents() = flushPendingEvents()

internal fun NativeViewHostSlot.runNativeViewDecodeFailureReset(reset: () -> Unit) =
    runDecodeFailureReset(reset)

internal fun NativeViewHostSlot.publishNativeViewScene(
    rev: Long,
    whole: Boolean,
    onCanvasUpdated: () -> Unit,
    onSyncDialogs: () -> Unit,
): Throwable? = publishScene(rev, whole, onCanvasUpdated, onSyncDialogs)

internal fun formatNativeViewErrorLogCore(tag: String, op: String, err: Throwable): String {
    val msg = try {
        err.message
    } catch (_: Throwable) {
        null
    }
    val detail = msg?.takeIf { it in SAFE_NATIVE_VIEW_HOST_DIAGNOSTICS }
    return if (detail != null) {
        "native view $op failed tag=$tag error=${err::class.java.simpleName} ($detail)"
    } else {
        "native view $op failed tag=$tag error=${err::class.java.simpleName}"
    }
}

/**
 * Incremental O(delta) index of non-clipping ancestors that hold an overflowing child, compiled
 * only when native views are enabled (`P1`/`P9`). Never rebuilds on text/color deltas or scrolling.
 */
internal class SceneOverflowIndex {
    private var overflowingNodes: HashSet<Int>? = null
    private var overflowAncestors: HashSet<Int>? = null
    private var ancestorsDirty: Boolean = false
    private var manualMode: Boolean = true
    private var manualRev: Long = Long.MIN_VALUE
    private var manualCount: Int = -1

    fun clear() {
        overflowingNodes?.clear()
        overflowAncestors?.clear()
        ancestorsDirty = false
        manualRev = Long.MIN_VALUE
        manualCount = -1
    }

    fun onRemove(id: Int) {
        if (overflowingNodes?.remove(id) == true || overflowAncestors?.contains(id) == true) {
            ancestorsDirty = true
        }
    }

    fun markDirtyOnTopologyChange(id: Int, parentChanged: Boolean, clipOrScrollChanged: Boolean) {
        if ((parentChanged && (overflowAncestors?.contains(id) == true || overflowingNodes?.contains(id) == true)) ||
            (clipOrScrollChanged && !overflowingNodes.isNullOrEmpty())
        ) {
            ancestorsDirty = true
        }
    }

    fun beginDelta() {
        manualMode = false
    }

    fun finishDelta(
        scene: SceneState,
        childTouched: ArrayList<Int>?,
        parentTouched: ArrayList<Int>?,
        oldEntries: ArrayList<SceneEntry>?,
    ) {
        if (childTouched != null) {
            for (id in childTouched) scene.nodes[id]?.let { refreshNode(scene, it) }
        }
        if (parentTouched != null) {
            for (pid in parentTouched) {
                val p = scene.nodes[pid] ?: continue
                for (cid in p.children) scene.nodes[cid]?.let { refreshNode(scene, it) }
            }
        }
        if (oldEntries != null) {
            for (e in oldEntries) if (e.nodeId != 0) scene.nodes[e.nodeId]?.let { refreshNode(scene, it) }
        }
        if (scene.entries.isNotEmpty()) {
            for (e in scene.entries) if (e.nodeId != 0) scene.nodes[e.nodeId]?.let { refreshNode(scene, it) }
        }
    }

    private fun refreshNode(scene: SceneState, c: SceneNode) {
        val pid = c.parentId
        val p = if (pid != 0) scene.nodes[pid] else null
        val overflows = p != null && !p.isScrollable && !p.clipEnabled && c.width > 0f && c.height > 0f && run {
            val cx0 = c.x + (scene.columnOf(c.id)?.colX ?: 0f)
            val cy0 = c.y
            cx0 < -1e-3f || cy0 < -1e-3f || cx0 + c.width > p.width + 1e-3f || cy0 + c.height > p.height + 1e-3f
        }
        val changed = if (overflows) {
            (overflowingNodes ?: HashSet<Int>(4).also { overflowingNodes = it }).add(c.id)
        } else {
            overflowingNodes?.remove(c.id) == true
        }
        if (changed) ancestorsDirty = true
    }

    fun isOverflowAncestor(scene: SceneState, id: Int): Boolean {
        if (manualMode && (manualRev != scene.revision || manualCount != scene.nodes.size)) {
            overflowingNodes?.clear()
            for (c in scene.nodes.values) refreshNode(scene, c)
            ancestorsDirty = true
            manualRev = scene.revision
            manualCount = scene.nodes.size
        }
        val ov = overflowingNodes
        if (ov == null || ov.isEmpty()) return false
        if (ancestorsDirty) {
            val ancs = overflowAncestors ?: HashSet<Int>(8).also { overflowAncestors = it }
            ancs.clear()
            for (cid in ov) {
                var ancId = scene.nodes[cid]?.parentId ?: 0
                var depth = 0
                while (ancId != 0 && depth < MAX_SCENE_DEPTH) {
                    val anc = scene.nodes[ancId] ?: break
                    if (anc.isScrollable || anc.clipEnabled) break
                    if (!ancs.add(ancId)) break
                    ancId = anc.parentId
                    depth++
                }
            }
            ancestorsDirty = false
        }
        return overflowAncestors?.contains(id) == true
    }
}

private fun ensureOverflowIndex(scene: SceneState): SceneOverflowIndex =
    (scene.overflowState as? SceneOverflowIndex) ?: SceneOverflowIndex().also { scene.overflowState = it }

internal fun sceneOverflowClear(scene: SceneState) {
    (scene.overflowState as? SceneOverflowIndex)?.clear()
}

internal fun sceneOverflowOnRemove(scene: SceneState, id: Int) {
    (scene.overflowState as? SceneOverflowIndex)?.onRemove(id)
}

internal fun sceneOverflowMarkDirtyOnTopology(
    scene: SceneState,
    id: Int,
    parentChanged: Boolean,
    clipOrScrollChanged: Boolean,
) {
    (scene.overflowState as? SceneOverflowIndex)?.markDirtyOnTopologyChange(id, parentChanged, clipOrScrollChanged)
}

internal fun sceneOverflowBeginDelta(scene: SceneState) {
    ensureOverflowIndex(scene).beginDelta()
}

internal fun sceneOverflowFinishDelta(
    scene: SceneState,
    childTouched: ArrayList<Int>?,
    parentTouched: ArrayList<Int>?,
    oldEntries: ArrayList<SceneEntry>?,
) {
    ensureOverflowIndex(scene).finishDelta(scene, childTouched, parentTouched, oldEntries)
}

internal fun sceneOverflowIsAncestor(scene: SceneState, id: Int): Boolean =
    ensureOverflowIndex(scene).isOverflowAncestor(scene, id)

private const val AX_PAINTED_OVERLAY_SENTINEL = Int.MIN_VALUE + 2

internal fun hitVirtualAtNativeViews(
    scene: SceneState,
    xDp: Float,
    yDp: Float,
    viewW: Float,
    viewH: Float,
    transformFor: (Int) -> GestureController.TransformState?,
    hiddenReorderRowId: Int,
    renderRootOverride: Int,
    nativeViewsEnabled: Boolean,
    includeSentinels: Boolean,
): Int {
    val hostId = AccessibilityNodeProvider.HOST_VIEW_ID
    if (xDp < 0f || yDp < 0f || xDp > viewW || yDp > viewH) return hostId
    val hasActiveModal = scene.hasActiveModalEntry()
    if (renderRootOverride != 0) {
        if (scene.isEffectivelyAxHidden(renderRootOverride)) return hostId
        val root = scene.nodes[renderRootOverride] ?: return hostId
        val colX = scene.columnOf(renderRootOverride)?.colX ?: 0f
        val hit = hitVirtualNodeNativeViews(
            scene = scene,
            node = root,
            localX = xDp + root.shownX + colX + scene.transforms.dx(root),
            localY = yDp + root.shownY + scene.transforms.dy(root),
            parentAlpha = 1f,
            clipBottomDp = viewH + root.shownY + scene.transforms.dy(root),
            transformFor = transformFor,
            hiddenReorderRowId = hiddenReorderRowId,
            hasActiveModal = hasActiveModal,
            allowDialogRoot = true,
            nativeViewsEnabled = nativeViewsEnabled,
        )
        if (hit == AX_PAINTED_OVERLAY_SENTINEL) return hostId
        val isSentinel = hit == CanvasAccessibility.OPAQUE_BARRIER_SENTINEL ||
            hit == CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
        return if (!includeSentinels && isSentinel) hostId else hit
    }
    var paintedOverlaySeen = false
    for (i in scene.roots.size - 1 downTo 0) {
        val root = scene.nodes[scene.roots[i]] ?: continue
        val hit = hitVirtualNodeNativeViews(
            scene = scene,
            node = root,
            localX = xDp,
            localY = yDp,
            parentAlpha = 1f,
            clipBottomDp = viewH,
            transformFor = transformFor,
            hiddenReorderRowId = hiddenReorderRowId,
            hasActiveModal = hasActiveModal,
            nativeViewsEnabled = nativeViewsEnabled,
        )
        if (hit == AX_PAINTED_OVERLAY_SENTINEL) {
            paintedOverlaySeen = true
            continue
        }
        if (hit == CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL) {
            val resolved = if (paintedOverlaySeen) {
                CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
            } else {
                CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
            }
            return if (includeSentinels) resolved else hostId
        }
        if (hit == CanvasAccessibility.OPAQUE_BARRIER_SENTINEL) {
            return if (includeSentinels) hit else hostId
        }
        if (hit != hostId) return hit
    }
    return hostId
}

private fun hitVirtualNodeNativeViews(
    scene: SceneState,
    node: SceneNode,
    localX: Float,
    localY: Float,
    parentAlpha: Float,
    clipBottomDp: Float,
    transformFor: (Int) -> GestureController.TransformState?,
    hiddenReorderRowId: Int,
    hasActiveModal: Boolean,
    allowDialogRoot: Boolean = false,
    nativeViewsEnabled: Boolean = false,
): Int {
    val hostId = AccessibilityNodeProvider.HOST_VIEW_ID
    if (node.isCovered || (node.isDialogRoot && !allowDialogRoot) || node.isAxHidden || node.id == hiddenReorderRowId) {
        return hostId
    }
    if (node.inert && !hasActiveModal) return hostId
    val gt = transformFor(node.id)
    val effAlpha = parentAlpha * node.opacity * (gt?.opacity ?: 1f)
    if (effAlpha <= 0f) return hostId
    val column = scene.columnOf(node.id)
    val colX = column?.colX ?: 0f
    val h = gt.heightOr(node.shownHeight)
    if (h <= 0f && (node.isScrollable || node.clipEnabled || node.children.isEmpty())) return hostId
    val dxNode = node.shownX + scene.transforms.dx(node)
    val dyNode = node.shownY + scene.transforms.dy(node)
    val nx: Float
    val ny: Float
    if (gt != null && gt.hasNonIdentity()) {
        if (gt.scale <= 0f) return hostId
        val cx = node.shownWidth * 0.5f
        val cy = h * 0.5f
        val dx = localX - (dxNode + colX + gt.tx + cx)
        val dy = localY - (dyNode + gt.ty + cy)
        val rad = -gt.rotateDeg * (Math.PI / 180.0)
        val c = cos(rad).toFloat()
        val s = sin(rad).toFloat()
        val sc = gt.scale
        nx = (dx * c - dy * s) / sc + cx
        ny = (dx * s + dy * c) / sc + cy
    } else {
        nx = localX - dxNode - colX
        ny = localY - dyNode
    }
    val inOwnBounds = node.shownWidth > 0f && h > 0f && nx >= 0f && ny >= 0f && nx <= node.shownWidth && ny <= h &&
        (column == null || (column.colW > 0f && nx <= column.colW))
    val allowOverflow = !node.isScrollable && !node.clipEnabled && node.children.isNotEmpty() &&
        (node.id in scene.gestureAncestors || scene.isOverflowAncestor(node.id))
    if (!inOwnBounds && !allowOverflow) return hostId
    val localClipBottom = clipBottomDp - dyNode - (gt?.ty ?: 0f)
    if (column != null && (nx < 0f || ny < 0f || nx > column.colW || ny > maxOf(h, localClipBottom))) {
        return hostId
    }
    val clipped = !node.isScrollable && node.clipEnabled &&
        (nx < node.clipX || ny < node.clipY || nx > node.clipX + node.clipW || ny > node.clipY + node.clipH)
    val childX = if (node.isScrollable) nx + node.scrollX else nx
    val childY = if (node.isScrollable) ny + node.scrollY else ny
    val nextClipBottom = when {
        node.isScrollable -> minOf(localClipBottom, h) + node.scrollY
        node.clipEnabled -> minOf(localClipBottom, node.clipY + node.clipH)
        column != null -> maxOf(h, localClipBottom)
        else -> localClipBottom
    }
    var paintedOverlaySeen = false
    if (!clipped) {
        for (i in node.children.size - 1 downTo 0) {
            val child = scene.nodes[node.children[i]] ?: continue
            val childHit = hitVirtualNodeNativeViews(
                scene = scene,
                node = child,
                localX = childX,
                localY = childY,
                parentAlpha = effAlpha,
                clipBottomDp = nextClipBottom,
                transformFor = transformFor,
                hiddenReorderRowId = hiddenReorderRowId,
                hasActiveModal = hasActiveModal,
                nativeViewsEnabled = nativeViewsEnabled,
            )
            if (childHit == AX_PAINTED_OVERLAY_SENTINEL) {
                paintedOverlaySeen = true
                continue
            }
            if (childHit == CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL) {
                return if (paintedOverlaySeen) {
                    if (inOwnBounds && !node.inert && !node.isPointerNone && CanvasAccessibility.isExposableNode(node)) {
                        node.id
                    } else {
                        CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
                    }
                } else {
                    CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
                }
            }
            if (childHit != hostId) {
                return if (childHit == CanvasAccessibility.OPAQUE_BARRIER_SENTINEL &&
                    inOwnBounds && !node.inert && !node.isPointerNone && CanvasAccessibility.isExposableNode(node)
                ) {
                    node.id
                } else {
                    childHit
                }
            }
        }
    }
    if (paintedOverlaySeen && (node.inert || !inOwnBounds || node.isPointerNone)) {
        return AX_PAINTED_OVERLAY_SENTINEL
    }
    if (node.inert || !inOwnBounds || node.isPointerNone) return hostId
    if (nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW) {
        if (!pointInsideRoundedNativeNode(node, nx, ny, h)) {
            return if (paintedOverlaySeen) AX_PAINTED_OVERLAY_SENTINEL else hostId
        }
        return if (paintedOverlaySeen) {
            CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
        } else {
            CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL
        }
    }
    if (CanvasAccessibility.isExposableNode(node)) return node.id
    val insideRounded = !nativeViewsEnabled || pointInsideRoundedNativeNode(node, nx, ny, h)
    val opaqueBarrier = scene.hasOpaqueBackground(node, OPAQUE_ALPHA_THRESHOLD) &&
        effAlpha >= OPAQUE_OPACITY_THRESHOLD && insideRounded
    if (opaqueBarrier) return CanvasAccessibility.OPAQUE_BARRIER_SENTINEL
    if (nativeViewsEnabled) {
        val painted = (node.bgColor ushr 24) != 0 || (EXACT_GRADIENTS_ENABLED && scene.gradients.isPainted(node.id))
        if (paintedOverlaySeen || (painted && effAlpha > 0f && insideRounded)) return AX_PAINTED_OVERLAY_SENTINEL
    }
    return hostId
}
