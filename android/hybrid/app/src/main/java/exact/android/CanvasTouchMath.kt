package exact.android

import android.graphics.Canvas
import android.graphics.Paint
import android.widget.EdgeEffect
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.roundToInt

internal typealias NativeViewPreLayerPunch = (
    Canvas,
    SceneNode,
    Float,
    Float,
    Float,
    Float,
    Int,
    (Int) -> GestureController.TransformState?,
    (Canvas, SceneNode, Float, Float) -> Unit,
) -> Unit

internal fun isCanvasTargetLive(
    scene: SceneState,
    nodeId: Int,
    generation: Int,
    rootOverride: Int = 0,
): Boolean {
    if (nodeId == 0) return false
    var node = scene.nodes[nodeId] ?: return false
    if (node.generation != generation || node.inert) return false
    val maxSteps = scene.nodes.size
    var steps = 0
    while (steps <= maxSteps) {
        val allowDialogRoot = rootOverride != 0 && node.id == rootOverride
        if (node.isCovered ||
            (node.isDialogRoot && !allowDialogRoot) ||
            node.opacity <= 0f
        ) {
            return false
        }
        if (allowDialogRoot) return true
        val pid = node.parentId
        if (pid == 0) return rootOverride == 0
        if (pid == node.id) return false
        node = scene.nodes[pid] ?: return rootOverride == 0
        steps++
    }
    return false
}

internal fun pickCanvasScrollAxisLock(
    scene: SceneState,
    scrollChain: IntArray,
    fallbackScrollId: Int,
    totalDxPx: Float,
    totalDyPx: Float,
): ExactCanvasView.ScrollAxisLock {
    val preferHorizontal = totalDxPx > totalDyPx
    if (preferHorizontal) {
        for (id in scrollChain) {
            val n = scene.nodes[id] ?: continue
            if (n.canScrollX) return ExactCanvasView.ScrollAxisLock(id, ExactCanvasView.SCROLL_AXIS_X)
        }
        for (id in scrollChain) {
            val n = scene.nodes[id] ?: continue
            if (n.canScrollY) return ExactCanvasView.ScrollAxisLock(id, ExactCanvasView.SCROLL_AXIS_Y)
        }
    } else {
        for (id in scrollChain) {
            val n = scene.nodes[id] ?: continue
            if (n.canScrollY) return ExactCanvasView.ScrollAxisLock(id, ExactCanvasView.SCROLL_AXIS_Y)
        }
        for (id in scrollChain) {
            val n = scene.nodes[id] ?: continue
            if (n.canScrollX) return ExactCanvasView.ScrollAxisLock(id, ExactCanvasView.SCROLL_AXIS_X)
        }
    }
    val fallback = scene.nodes[fallbackScrollId]
    if (fallback != null && fallback.isScrollable) {
        if (fallback.canScrollX && (!fallback.canScrollY || preferHorizontal)) {
            return ExactCanvasView.ScrollAxisLock(fallbackScrollId, ExactCanvasView.SCROLL_AXIS_X)
        }
        if (fallback.canScrollY) {
            return ExactCanvasView.ScrollAxisLock(fallbackScrollId, ExactCanvasView.SCROLL_AXIS_Y)
        }
        val axis = if (preferHorizontal) {
            ExactCanvasView.SCROLL_AXIS_X
        } else {
            ExactCanvasView.SCROLL_AXIS_Y
        }
        return ExactCanvasView.ScrollAxisLock(fallbackScrollId, axis)
    }
    return ExactCanvasView.ScrollAxisLock(0, ExactCanvasView.SCROLL_AXIS_NONE)
}

// Forward and backward prefer a vertical page. A directional request never switches axes.
internal fun computeCanvasAccessibilityScrollAxis(node: SceneNode, forward: Boolean, axis: Int): Int {
    if (axis != ExactCanvasView.SCROLL_AXIS_X && node.canScrollY) {
        val remaining = if (forward) node.maxScrollY - node.scrollY else node.scrollY
        if (remaining > 0.5f) return ExactCanvasView.SCROLL_AXIS_Y
    }
    if (axis != ExactCanvasView.SCROLL_AXIS_Y && node.canScrollX) {
        val remaining = if (forward) node.maxScrollX - node.scrollX else node.scrollX
        if (remaining > 0.5f) return ExactCanvasView.SCROLL_AXIS_X
    }
    return ExactCanvasView.SCROLL_AXIS_NONE
}

internal fun computeCanvasAccessibilityScrollStep(
    node: SceneNode,
    forward: Boolean,
    axis: Int = ExactCanvasView.SCROLL_AXIS_NONE,
): ExactCanvasView.ScrollStepResult? {
    val direction = if (forward) 1f else -1f
    return when (computeCanvasAccessibilityScrollAxis(node, forward, axis)) {
        ExactCanvasView.SCROLL_AXIS_Y -> {
            val page = (node.shownHeight * 0.8f).coerceAtLeast(1f)
            ExactCanvasView.ScrollStepResult(
                node.scrollX,
                (node.scrollY + direction * page).coerceIn(0f, node.maxScrollY),
            )
        }
        ExactCanvasView.SCROLL_AXIS_X -> {
            val page = (node.shownWidth * 0.8f).coerceAtLeast(1f)
            ExactCanvasView.ScrollStepResult(
                (node.scrollX + direction * page).coerceIn(0f, node.maxScrollX),
                node.scrollY,
            )
        }
        else -> null
    }
}

/**
 * Return whether `(x, y)` inside `[0, width] x [0, height]` falls outside any rounded corner arc
 * `(rTL, rTR, rBR, rBL)` in the same unit (px or dp). Shared by hit-testing, accessibility
 * rounded-box occlusion, and backdrop full-coverage checks.
 */
internal fun pointOutsideClosedRoundedCorners(
    x: Float,
    y: Float,
    width: Float,
    height: Float,
    rTL: Float,
    rTR: Float,
    rBR: Float,
    rBL: Float,
): Boolean {
    if (rTL > 0.5f && x < rTL && y < rTL) {
        val dx = rTL - x
        val dy = rTL - y
        if (dx * dx + dy * dy > rTL * rTL + 1e-3f) return true
    }
    if (rTR > 0.5f && x > width - rTR && y < rTR) {
        val dx = x - (width - rTR)
        val dy = rTR - y
        if (dx * dx + dy * dy > rTR * rTR + 1e-3f) return true
    }
    if (rBR > 0.5f && x > width - rBR && y > height - rBR) {
        val dx = x - (width - rBR)
        val dy = y - (height - rBR)
        if (dx * dx + dy * dy > rBR * rBR + 1e-3f) return true
    }
    if (rBL > 0.5f && x < rBL && y > height - rBL) {
        val dx = rBL - x
        val dy = y - (height - rBL)
        if (dx * dx + dy * dy > rBL * rBL + 1e-3f) return true
    }
    return false
}

/**
 * Return whether `(x, y)` lies outside a box `[0, width) x [0, height)` clipped by per-corner
 * circular radii `(rTL, rTR, rBR, rBL)` in the same unit (px or dp).
 */
internal fun pointOutsideRoundedRect(
    x: Float,
    y: Float,
    width: Float,
    height: Float,
    rTL: Float,
    rTR: Float,
    rBR: Float,
    rBL: Float,
): Boolean = x < 0f || x >= width || y < 0f || y >= height ||
    pointOutsideClosedRoundedCorners(x, y, width, height, rTL, rTR, rBR, rBL)

/** Shared rounded-corner boundary check for `KIND_NATIVE_VIEW` touch and Explore-by-Touch. */
internal fun pointInsideRoundedNativeNode(
    node: SceneNode,
    localX: Float,
    localY: Float,
    effH: Float,
): Boolean {
    val maxR = minOf(node.shownWidth, effH) * 0.5f
    val rTL = node.radiusTL.coerceIn(0f, maxR)
    val rTR = node.radiusTR.coerceIn(0f, maxR)
    val rBR = node.radiusBR.coerceIn(0f, maxR)
    val rBL = node.radiusBL.coerceIn(0f, maxR)
    if (maxOf(rTL, rTR, rBR, rBL) <= 0.5f) return true
    return localX >= 0f && localX <= node.shownWidth && localY >= 0f && localY <= effH &&
        !pointOutsideClosedRoundedCorners(localX, localY, node.shownWidth, effH, rTL, rTR, rBR, rBL)
}

internal fun drawOverscrollEdges(
    canvas: Canvas,
    wPx: Float,
    hPx: Float,
    topEdge: EdgeEffect,
    bottomEdge: EdgeEffect,
    leftEdge: EdgeEffect,
    rightEdge: EdgeEffect,
): Boolean {
    var needsInvalidate = false
    if (!topEdge.isFinished) {
        val es = canvas.save()
        topEdge.setSize(wPx.roundToInt(), hPx.roundToInt())
        if (topEdge.draw(canvas)) needsInvalidate = true
        canvas.restoreToCount(es)
    }
    if (!bottomEdge.isFinished) {
        val es = canvas.save()
        canvas.translate(wPx, hPx)
        canvas.rotate(180f)
        bottomEdge.setSize(wPx.roundToInt(), hPx.roundToInt())
        if (bottomEdge.draw(canvas)) needsInvalidate = true
        canvas.restoreToCount(es)
    }
    if (!leftEdge.isFinished) {
        val es = canvas.save()
        canvas.rotate(270f)
        canvas.translate(-hPx, 0f)
        leftEdge.setSize(hPx.roundToInt(), wPx.roundToInt())
        if (leftEdge.draw(canvas)) needsInvalidate = true
        canvas.restoreToCount(es)
    }
    if (!rightEdge.isFinished) {
        val es = canvas.save()
        canvas.rotate(90f)
        canvas.translate(0f, -wPx)
        rightEdge.setSize(hPx.roundToInt(), wPx.roundToInt())
        if (rightEdge.draw(canvas)) needsInvalidate = true
        canvas.restoreToCount(es)
    }
    return needsInvalidate
}

internal inline fun isNodeOccludedByOpaqueChild(
    scene: SceneState,
    node: SceneNode,
    parentHasRadius: Boolean,
    pbOutId: Int,
    nativeViewsEnabled: Boolean,
    transformFor: (Int) -> GestureController.TransformState?,
): Boolean {
    if (parentHasRadius || node.isScrollable || node.children.isEmpty()) return false
    for (cid in node.children) {
        if (pbOutId != 0 && cid == pbOutId) continue
        val child = scene.nodes[cid] ?: continue
        if (child.isCovered || child.isDialogRoot || child.opacity < 0.999f || scene.transforms.hasTransform(child.id)) continue
        if (nativeViewsEnabled && child.kind == KIND_NATIVE_VIEW) continue
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            val cgt = transformFor(child.id)
            if (cgt != null && (cgt.opacity < 0.999f || cgt.hasNonIdentity() || !cgt.heightOverride.isNaN())) continue
        }
        if (!scene.hasOpaqueBackground(child, 255)) continue
        if (child.radiusTL > 0f || child.radiusTR > 0f || child.radiusBR > 0f || child.radiusBL > 0f) continue
        if (child.shownX <= 0.5f &&
            child.shownY <= 0.5f &&
            child.shownX + child.shownWidth >= node.shownWidth - 0.5f &&
            child.shownY + child.shownHeight >= node.shownHeight - 0.5f
        ) {
            return true
        }
    }
    return false
}

internal fun drawBoxBorders(
    canvas: Canvas,
    wPx: Float,
    hPx: Float,
    bt: Float,
    br: Float,
    bb: Float,
    bl: Float,
    cTop: Int,
    cRight: Int,
    cBottom: Int,
    cLeft: Int,
    uniformRadiusPx: Float,
    strokePaint: Paint,
    fillPaint: Paint,
) {
    if (bt <= 0f && br <= 0f && bb <= 0f && bl <= 0f) return
    val uniformWidth = bt == br && br == bb && bb == bl && bt > 0f
    val uniformColor = cTop == cRight && cRight == cBottom && cBottom == cLeft
    if (uniformWidth && uniformColor && cTop != 0) {
        strokePaint.strokeWidth = bt
        strokePaint.color = cTop
        val half = bt * 0.5f
        if (uniformRadiusPx > 0f) {
            val r = (uniformRadiusPx - half).coerceAtLeast(0f)
            canvas.drawRoundRect(half, half, wPx - half, hPx - half, r, r, strokePaint)
        } else {
            canvas.drawRect(half, half, wPx - half, hPx - half, strokePaint)
        }
        return
    }
    if (bt > 0f && cTop != 0) {
        fillPaint.color = cTop
        canvas.drawRect(0f, 0f, wPx, bt, fillPaint)
    }
    if (bb > 0f && cBottom != 0) {
        fillPaint.color = cBottom
        canvas.drawRect(0f, hPx - bb, wPx, hPx, fillPaint)
    }
    if (bl > 0f && cLeft != 0) {
        fillPaint.color = cLeft
        canvas.drawRect(0f, 0f, bl, hPx, fillPaint)
    }
    if (br > 0f && cRight != 0) {
        fillPaint.color = cRight
        canvas.drawRect(wPx - br, 0f, wPx, hPx, fillPaint)
    }
}

// Core chooses the observed axis. A clipped child can overflow in both directions.
internal fun SceneNode.moveScroll(x: Float, y: Float): Boolean {
    val before = reportOffset
    scrollX = x
    scrollY = y
    return reportOffset != before
}

internal interface VideoTouch {
    val accessibilityView: android.view.View? get() = null
    fun hitsBar(fromBottomDp: Float): Boolean
    fun tap()
}

internal fun shouldFirePressOnUp(
    dragging: Boolean,
    downTargetId: Int,
    downTargetGen: Int,
    scene: SceneState,
    downX: Float,
    downY: Float,
    upX: Float,
    upY: Float,
    touchSlopPx: Float,
    videoTap: VideoTouch? = null,
): Boolean {
    if (dragging || downTargetId == 0) return false
    // The down point passed the transformed hit test. Motion within slop stays a tap.
    if (ExactCanvasView.exceededTouchSlop(abs(upX - downX), abs(upY - downY), touchSlopPx)) return false
    val live = scene.nodes[downTargetId] ?: return false
    if (live.inert || live.isDisabled || live.isPointerNone || live.generation != downTargetGen) return false
    if (EXACT_VIDEO_CONTROLS_ENABLED && videoTap != null) {
        return live.kind == KIND_VIDEO && scene.videoControls?.invoke(live.id) === videoTap
    }
    return live.isPressable
}

internal fun OverScroller.releaseScroll(
    scene: SceneState, node: SceneNode, across: Boolean, velocity: Float, minVelocity: Int, density: Float,
): Boolean {
    val maximum = if (across) node.maxScrollX else node.maxScrollY
    val coast = abs(velocity) >= minVelocity
    if (maximum <= 0f || (!coast && !SCROLL_SNAP)) return false
    val x = (node.scrollX * density).roundToInt()
    val y = (node.scrollY * density).roundToInt()
    if (coast) {
        val limit = (maximum * density).roundToInt()
        if (across) {
            fling(x, y, velocity.roundToInt(), 0, 0, limit, y, y)
        } else {
            fling(x, y, 0, velocity.roundToInt(), x, x, 0, limit)
        }
    }
    if (!SCROLL_SNAP) return coast

    // Choose in document points before rounding the destination to a display pixel.
    val projected = when {
        !coast -> if (across) node.scrollX else node.scrollY
        across -> finalX / density
        else -> finalY / density
    }
    val target = scene.snapTarget(node, across, projected)
    if (target == projected) return coast
    val delta = (target * density).roundToInt() - (if (across) x else y)
    if (delta == 0) {
        if (coast) forceFinished(true)
        return false
    }
    startScroll(x, y, if (across) delta else 0, if (across) 0 else delta)
    return true
}
