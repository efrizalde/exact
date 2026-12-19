package exact.android

import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

internal class VideoProjection(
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
    val alpha: Float,
    val scale: Float,
    val rotationDeg: Float,
)

internal class VideoAffine2D {
    // Column-vector 2D affine matrix: x' = a*x + c*y + tx, y' = b*x + d*y + ty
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

    fun preRotate(deg: Float, px: Float, py: Float) {
        preTranslate(px, py)
        val rad = deg * (Math.PI / 180.0)
        val cosV = cos(rad).toFloat()
        val sinV = sin(rad).toFloat()
        val na = a * cosV + c * sinV
        val nb = b * cosV + d * sinV
        val nc = -a * sinV + c * cosV
        val nd = -b * sinV + d * cosV
        a = na; b = nb; c = nc; d = nd
        preTranslate(-px, -py)
    }

    fun preScale(sx: Float, sy: Float, px: Float, py: Float) {
        preTranslate(px, py)
        a *= sx; b *= sx
        c *= sy; d *= sy
        preTranslate(-px, -py)
    }

    fun mapX(x: Float, y: Float): Float = a * x + c * y + tx
    fun mapY(x: Float, y: Float): Float = b * x + d * y + ty

    fun mapRectBounds(l: Float, t: Float, r: Float, b: Float, out: FloatArray) {
        val x0 = mapX(l, t); val y0 = mapY(l, t)
        val x1 = mapX(r, t); val y1 = mapY(r, t)
        val x2 = mapX(l, b); val y2 = mapY(l, b)
        val x3 = mapX(r, b); val y3 = mapY(r, b)
        out[0] = min(min(x0, x1), min(x2, x3))
        out[1] = min(min(y0, y1), min(y2, y3))
        out[2] = max(max(x0, x1), max(x2, x3))
        out[3] = max(max(y0, y1), max(y2, y3))
    }

    fun invertTo(out: VideoAffine2D): Boolean {
        val det = a * d - b * c
        if (abs(det) < 1e-6f) return false
        val invDet = 1f / det
        out.a = d * invDet
        out.b = -b * invDet
        out.c = -c * invDet
        out.d = a * invDet
        out.tx = (c * ty - d * tx) * invDet
        out.ty = (b * tx - a * ty) * invDet
        return true
    }
}

/**
 * Project a `<video>` node through all ancestor transforms, pivots, scroll offsets, and
 * clips using the exact same top-down 2D affine composition as `ExactCanvasView`.
 * Returns `null` when covered, zero-opacity, zero-sized, or clipped completely out of view.
 */
internal fun projectVideoGeometryImpl(
    scene: SceneState,
    node: SceneNode,
    hiddenReorderRowId: Int = 0,
    transformFor: (Int) -> GestureController.TransformState? = { null },
): VideoProjection? {
    if (node.kind != KIND_VIDEO || node.isCovered || node.isDialogRoot || node.opacity <= 0f || node.shownWidth <= 0f ||
        (hiddenReorderRowId != 0 && node.id == hiddenReorderRowId)
    ) {
        return null
    }
    val gtSelf = transformFor(node.id)
    val effH = gtSelf.heightOr(node.shownHeight)
    if (effH <= 0f) return null
    var effAlpha = node.opacity * (gtSelf?.opacity ?: 1f)
    if (effAlpha <= 0f) return null

    val chain = IntArray(MAX_SCENE_DEPTH)
    var depth = 0
    var pid = node.parentId
    while (pid != 0 && depth < MAX_SCENE_DEPTH) {
        if (hiddenReorderRowId != 0 && pid == hiddenReorderRowId) return null
        val p = scene.nodes[pid] ?: return null
        if (p.isCovered || p.isDialogRoot || p.opacity <= 0f) return null
        val pgt = transformFor(pid)
        effAlpha *= p.opacity * (pgt?.opacity ?: 1f)
        if (effAlpha <= 0f) return null
        chain[depth++] = pid
        pid = p.parentId
    }

    val m = VideoAffine2D()
    var effRotate = 0f
    var clipLeft = Float.NEGATIVE_INFINITY
    var clipTop = Float.NEGATIVE_INFINITY
    var clipRight = Float.POSITIVE_INFINITY
    var clipBottom = Float.POSITIVE_INFINITY
    val bounds = FloatArray(4)

    for (i in depth - 1 downTo 0) {
        val aid = chain[i]
        val p = scene.nodes[aid] ?: return null
        val pgt = transformFor(aid)
        val col = scene.columnOf(aid)
        val pH = pgt.heightOr(p.shownHeight)
        m.preTranslate(
            p.shownX + scene.transforms.dx(p) + (col?.colX ?: 0f) + (pgt?.tx ?: 0f),
            p.shownY + scene.transforms.dy(p) + (pgt?.ty ?: 0f),
        )
        if (pgt != null && pgt.hasNonIdentity()) {
            if (pgt.rotateDeg != 0f) {
                m.preRotate(pgt.rotateDeg, p.shownWidth * 0.5f, pH * 0.5f)
                effRotate += pgt.rotateDeg
            }
            if (pgt.scale != 1f) {
                m.preScale(pgt.scale, pgt.scale, p.shownWidth * 0.5f, pH * 0.5f)
            }
        }
        if (col != null && col.colW > 0f) {
            m.mapRectBounds(0f, 0f, col.colW, max(pH, 1e6f), bounds)
            clipLeft = max(clipLeft, bounds[0])
            clipRight = min(clipRight, bounds[2])
        }
        if (p.isScrollable) {
            m.mapRectBounds(0f, 0f, p.shownWidth, pH, bounds)
            clipLeft = max(clipLeft, bounds[0])
            clipTop = max(clipTop, bounds[1])
            clipRight = min(clipRight, bounds[2])
            clipBottom = min(clipBottom, bounds[3])
            m.preTranslate(-p.scrollX, -p.scrollY)
        } else if (p.clipEnabled) {
            m.mapRectBounds(p.clipX, p.clipY, p.clipX + p.clipW, p.clipY + p.clipH, bounds)
            clipLeft = max(clipLeft, bounds[0])
            clipTop = max(clipTop, bounds[1])
            clipRight = min(clipRight, bounds[2])
            clipBottom = min(clipBottom, bounds[3])
        }
    }

    // Apply the video node's own placement, column offset, and gesture transform.
    val selfCol = scene.columnOf(node.id)
    m.preTranslate(
        node.shownX + scene.transforms.dx(node) + (selfCol?.colX ?: 0f) + (gtSelf?.tx ?: 0f),
        node.shownY + scene.transforms.dy(node) + (gtSelf?.ty ?: 0f),
    )
    if (gtSelf != null && gtSelf.hasNonIdentity()) {
        if (gtSelf.rotateDeg != 0f) {
            m.preRotate(gtSelf.rotateDeg, node.shownWidth * 0.5f, effH * 0.5f)
            effRotate += gtSelf.rotateDeg
        }
        if (gtSelf.scale != 1f) {
            m.preScale(gtSelf.scale, gtSelf.scale, node.shownWidth * 0.5f, effH * 0.5f)
        }
    }
    if (selfCol != null && selfCol.colW > 0f) {
        m.mapRectBounds(0f, 0f, selfCol.colW, max(effH, 1e6f), bounds)
        clipLeft = max(clipLeft, bounds[0])
        clipRight = min(clipRight, bounds[2])
    }

    // Compute exact transformed video center and bounding box in root dp.
    val centerX = m.mapX(node.shownWidth * 0.5f, effH * 0.5f)
    val centerY = m.mapY(node.shownWidth * 0.5f, effH * 0.5f)
    val effScale = hypot(m.a.toDouble(), m.b.toDouble()).toFloat().coerceAtLeast(0.0001f)
    m.mapRectBounds(0f, 0f, node.shownWidth, effH, bounds)
    val visLeft = max(bounds[0], clipLeft)
    val visTop = max(bounds[1], clipTop)
    val visRight = min(bounds[2], clipRight)
    val visBottom = min(bounds[3], clipBottom)
    if (visRight <= visLeft || visBottom <= visTop) return null

    // Position the TextureView so its center (where Android's View scale/rotation pivots
    // by default) sits at (centerX, centerY) in root dp.
    val leftDp = centerX - node.shownWidth * 0.5f
    val topDp = centerY - effH * 0.5f

    // Project the root-space visible intersection back into the TextureView's local
    // unscaled coordinates for `View.clipBounds`.
    var localClipL = 0f
    var localClipT = 0f
    var localClipR = node.shownWidth
    var localClipB = effH
    if (visLeft > bounds[0] + 0.01f || visTop > bounds[1] + 0.01f ||
        visRight < bounds[2] - 0.01f || visBottom < bounds[3] - 0.01f
    ) {
        val inv = VideoAffine2D()
        if (m.invertTo(inv)) {
            val localBounds = FloatArray(4)
            inv.mapRectBounds(visLeft, visTop, visRight, visBottom, localBounds)
            localClipL = localBounds[0].coerceIn(0f, node.shownWidth)
            localClipT = localBounds[1].coerceIn(0f, effH)
            localClipR = localBounds[2].coerceIn(localClipL, node.shownWidth)
            localClipB = localBounds[3].coerceIn(localClipT, effH)
        }
    }

    return VideoProjection(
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
        alpha = effAlpha.coerceIn(0f, 1f),
        scale = effScale,
        rotationDeg = effRotate,
    )
}
