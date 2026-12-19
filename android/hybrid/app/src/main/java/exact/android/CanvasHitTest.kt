package exact.android

import kotlin.math.cos
import kotlin.math.sin

internal typealias ListLanding = () -> Pair<Float, Float>?

internal data class CanvasHitResult(
    var pressableId: Int = 0,
    var pressableGen: Int = 0,
    var pressableX: Float = 0f,
    var pressableY: Float = 0f,
    var pressableTouchX: Float = 0f,
    var pressableTouchY: Float = 0f,
    var pressableW: Float = 0f,
    var pressableH: Float = 0f,
    var scrollId: Int = 0,
    val scrollables: ArrayList<Int> = ArrayList(4),
    val gestures: ArrayList<Int> = ArrayList(4),
) {
    var nativeViewId: Int = 0
    var videoTap: VideoTouch? = null
    var hitAny: Boolean = false

    fun press(node: SceneNode, sx: Float, sy: Float, nx: Float, ny: Float, height: Float) {
        pressableId = node.id
        pressableGen = node.generation
        pressableX = sx
        pressableY = sy
        pressableTouchX = sx + nx
        pressableTouchY = sy + ny
        pressableW = node.shownWidth
        pressableH = height
    }

    private var axes = 3
    private data class Candidate(val id: Int, val generation: Int, val axes: Int)
    private val candidates = ArrayList<Candidate>(2)

    // The hit unwinds from child to parent. An outer policy cannot revoke an inner pan.
    fun include(node: SceneNode) {
        val touch = node.motion?.touch ?: 0
        axes = axes and when (touch) {
            1 -> 0
            2 -> ExactCanvasView.SCROLL_AXIS_X
            3 -> ExactCanvasView.SCROLL_AXIS_Y
            else -> 3
        }
        if (node.hasGesture || node.isReorderHandle) gestures.add(node.id)
        if (!node.isScrollable || axes == 0) return
        if (axes == ExactCanvasView.SCROLL_AXIS_X && !node.canScrollX) return
        if (axes == ExactCanvasView.SCROLL_AXIS_Y && !node.canScrollY) return
        candidates.add(Candidate(node.id, node.generation, axes))
        scrollables.add(node.id)
        if (scrollId == 0) scrollId = node.id
    }

    var landing: ListLanding? = null
    fun trackScroll(node: SceneNode, end: ListLanding) {
        landing = end
        candidates.add(Candidate(node.id, node.generation, 3))
    }

    fun live(scene: SceneState, id: Int) =
        candidates.any { it.id == id && scene.nodes[id]?.generation == it.generation }

    fun choose(scene: SceneState, dx: Float, dy: Float): ExactCanvasView.ScrollAxisLock {
        val axis = if (dx > dy) ExactCanvasView.SCROLL_AXIS_X else ExactCanvasView.SCROLL_AXIS_Y
        val valid = candidates.filter { c ->
            val n = scene.nodes[c.id]
            n != null && n.generation == c.generation && n.isScrollable && !n.inert &&
                (c.axes and axis) != 0
        }
        if (valid.isEmpty()) return ExactCanvasView.ScrollAxisLock(0, ExactCanvasView.SCROLL_AXIS_NONE)
        val ids = IntArray(valid.size) { valid[it].id }
        return ExactCanvasView.pickScrollAxisLock(scene, ids, ids[0], dx, dy)
    }

    fun gestureChain(): IntArray =
        if (gestures.isEmpty()) SceneNode.EMPTY_INTS else IntArray(gestures.size) { gestures[it] }

    fun scrollChain(): IntArray =
        if (scrollables.isEmpty()) SceneNode.EMPTY_INTS else IntArray(scrollables.size) { scrollables[it] }
}

internal fun hitTestScene(
    scene: SceneState,
    renderRootOverride: Int,
    transformFor: (Int) -> GestureController.TransformState?,
    xDp: Float,
    yDp: Float,
    nativeViewsEnabled: Boolean = EXACT_NATIVE_VIEWS_ENABLED && scene.trackNativeViews,
    hiddenReorderRowId: Int = 0,
): CanvasHitResult {
    val result = CanvasHitResult()
    val hasActiveModal = scene.hasActiveModalEntry()
    if (renderRootOverride != 0) {
        val root = scene.nodes[renderRootOverride]
        if (root != null) {
            val colX = scene.columnOf(renderRootOverride)?.colX ?: 0f
            val offX = root.shownX + colX + scene.transforms.dx(root)
            val offY = root.shownY + scene.transforms.dy(root)
            hitTestNode(
                scene,
                transformFor,
                root,
                xDp + offX,
                yDp + offY,
                -offX,
                -offY,
                result,
                hasActiveModal = hasActiveModal,
                allowDialogRoot = true,
                nativeViewsEnabled = nativeViewsEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
            )
        }
        return result
    }
    for (i in scene.roots.size - 1 downTo 0) {
        val root = scene.nodes[scene.roots[i]] ?: continue
        if (hitTestNode(
                scene,
                transformFor,
                root,
                xDp,
                yDp,
                0f,
                0f,
                result,
                hasActiveModal = hasActiveModal,
                nativeViewsEnabled = nativeViewsEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
            )
        ) {
            break
        }
    }
    return result
}

private fun hitTestNode(
    scene: SceneState,
    transformFor: (Int) -> GestureController.TransformState?,
    node: SceneNode,
    localX: Float,
    localY: Float,
    screenOffsetX: Float,
    screenOffsetY: Float,
    out: CanvasHitResult,
    hasActiveModal: Boolean,
    allowDialogRoot: Boolean = false,
    nativeViewsEnabled: Boolean = false,
    hiddenReorderRowId: Int = 0,
): Boolean {
    if (node.isCovered || (node.isDialogRoot && !allowDialogRoot) || node.opacity <= 0f ||
        (EXACT_NATIVE_VIEWS_ENABLED && hiddenReorderRowId != 0 && node.id == hiddenReorderRowId)
    ) {
        return false
    }
    if (node.inert && !hasActiveModal) return false
    val gt = transformFor(node.id)
    if (EXACT_NATIVE_VIEWS_ENABLED && gt != null && gt.opacity <= 0f) return false
    val effH = gt.heightOr(node.shownHeight)
    val column = scene.columnOf(node.id)
    val colX = column?.colX ?: 0f
    val nx: Float
    val ny: Float
    val sx: Float
    val sy: Float
    val dxNode = node.shownX + scene.transforms.dx(node)
    val dyNode = node.shownY + scene.transforms.dy(node)
    if (gt != null && gt.hasNonIdentity()) {
        if (EXACT_NATIVE_VIEWS_ENABLED && gt.scale <= 0f) return false
        val cx = node.shownWidth * 0.5f
        val cy = effH * 0.5f
        val dx = localX - (dxNode + colX + gt.tx + cx)
        val dy = localY - (dyNode + gt.ty + cy)
        val rad = -gt.rotateDeg * (Math.PI / 180.0)
        val c = cos(rad).toFloat()
        val s = sin(rad).toFloat()
        val sc = if (EXACT_NATIVE_VIEWS_ENABLED) gt.scale else gt.scale.coerceAtLeast(0.05f)
        nx = (dx * c - dy * s) / sc + cx
        ny = (dx * s + dy * c) / sc + cy
        sx = screenOffsetX + dxNode + colX + gt.tx
        sy = screenOffsetY + dyNode + gt.ty
    } else {
        nx = localX - dxNode - colX
        ny = localY - dyNode
        sx = screenOffsetX + dxNode + colX
        sy = screenOffsetY + dyNode
    }
    val allowOverflow = !node.isScrollable && !node.clipEnabled && node.children.isNotEmpty() && scene.isOverflowAncestor(node.id)
    if (effH <= 0f && !allowOverflow) return false
    val inside = effH > 0f && nx >= 0f && ny >= 0f && nx <= node.shownWidth && ny <= effH
    if (!allowOverflow) {
        if (!inside && (node.isScrollable || node.clipEnabled || node.id !in scene.gestureAncestors)) return false
    }
    if (column != null && (nx > column.colW || (EXACT_NATIVE_VIEWS_ENABLED && (nx < 0f || ny < 0f)))) return false

    val childX = if (node.isScrollable) nx + node.scrollX else nx
    val childY = if (node.isScrollable) ny + node.scrollY else ny
    val childSx = if (node.isScrollable) sx - node.scrollX else sx
    val childSy = if (node.isScrollable) sy - node.scrollY else sy
    // Children outside a clipping container's rect are not drawn, so they are not hit.
    val clipped = node.kind == KIND_SVG || !node.isScrollable && node.clipEnabled &&
        (nx < node.clipX || ny < node.clipY || nx > node.clipX + node.clipW || ny > node.clipY + node.clipH)
    for (i in node.children.size - 1 downTo 0) {
        if (clipped) break
        val child = scene.nodes[node.children[i]] ?: continue
        if (hitTestNode(
                scene,
                transformFor,
                child,
                childX,
                childY,
                childSx,
                childSy,
                out,
                hasActiveModal = hasActiveModal,
                nativeViewsEnabled = nativeViewsEnabled,
                hiddenReorderRowId = hiddenReorderRowId,
            )
        ) {
            if (!node.inert) {
                out.include(node)
                if (inside && out.pressableId == 0 && node.isPressable && !node.isDisabled && !node.isPointerNone) {
                    out.press(node, sx, sy, nx, ny, effH)
                }
            }
            return true
        }
    }
    if (node.inert || !inside || node.isPointerNone) return false
    if (EXACT_VIDEO_CONTROLS_ENABLED && node.kind == KIND_VIDEO && !node.isDisabled) {
        val controls = scene.videoControls?.invoke(node.id)
        if (controls != null && pointInsideRoundedNativeNode(node, nx, ny, effH)) {
            // Only the visible bar takes the native stream. Keep body drags on
            // the canvas even if scrolling retires the player before release.
            if (controls.hitsBar(effH - ny)) {
                out.nativeViewId = node.id
            } else {
                out.videoTap = controls
                out.press(node, sx, sy, nx, ny, effH)
            }
            out.hitAny = true
            out.include(node)
            return true
        }
    }
    if (EXACT_NATIVE_VIEWS_ENABLED && nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW && node.shownWidth > 0f && effH > 0f) {
        if (!pointInsideRoundedNativeNode(node, nx, ny, effH)) return false
        if (!node.isDisabled) out.nativeViewId = node.id
        out.hitAny = true
        out.include(node)
        return true
    }
    if (!node.hasGesture && !node.isReorderHandle && !node.isScrollable &&
        node.bgColor == 0 && (!EXACT_GRADIENTS_ENABLED || !scene.gradients.isPainted(node.id)) &&
        (!node.isPressable || node.isDisabled) && (node.motion?.touch ?: 0) == 0) return false
    if (EXACT_NATIVE_VIEWS_ENABLED && nativeViewsEnabled &&
        !node.hasGesture && !node.isReorderHandle && !node.isScrollable &&
        (!node.isPressable || node.isDisabled) && (node.motion?.touch ?: 0) == 0 &&
        node.shownWidth > 0f && effH > 0f && !pointInsideRoundedNativeNode(node, nx, ny, effH)
    ) return false
    if (EXACT_NATIVE_VIEWS_ENABLED) out.hitAny = true
    out.include(node)
    if (node.isPressable && !node.isDisabled && !node.isPointerNone && out.pressableId == 0) {
        out.press(node, sx, sy, nx, ny, effH)
        return true
    }
    return true
}
