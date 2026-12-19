package exact.android

import android.widget.OverScroller
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.roundToInt

internal const val LIST_REVEALS = true

// Validate the full batch before moving any viewport. The native view tail can follow it.
internal fun readListReveals(buf: ByteBuffer): ByteBuffer? {
    if (buf.remaining() < 4 || buf.getInt(buf.position()) != 0x45585256) return null
    check(buf.remaining() >= 8) { "truncated EXRV header" }
    buf.int
    val count = buf.int
    check(count in 1..buf.remaining() / 24) { "invalid EXRV count" }
    val rows = buf.slice().order(ByteOrder.LITTLE_ENDIAN)
    rows.limit(count * 24)
    repeat(count) {
        buf.int
        when (buf.int) {
            0 -> buf.position(buf.position() + 16)
            1 -> check(buf.int in 0..3 && buf.int in 0..3 && buf.int in 0..1 && buf.int == 0)
            2 -> check(buf.float.isFinite() && buf.long == 0L && buf.int == 0)
            else -> error("unknown EXRV command")
        }
    }
    return rows
}

private fun aligned(
    current: Float, port: Float, low: Float, high: Float,
    start: Float, end: Float, alignment: Int,
): Float {
    val spare = (port - (high - low)).coerceAtLeast(0f)
    val scale = if (start + end > spare) spare / (start + end) else 1f
    val lo = low - start * scale
    val hi = high + end * scale
    return when (alignment) {
        0 -> lo
        1 -> (lo + hi - port) / 2f
        2 -> hi - port
        else -> {
            val before = lo < current
            val after = hi > current + port
            if (before == after) current else if (before == (hi - lo <= port)) lo else hi - port
        }
    }
}

private data class ListStep(val owner: SceneNode, val left: Float, val top: Float)

private class RowReveal(
    val id: Int,
    val generation: Int,
    val block: Int,
    val inline: Int,
    val offset: Float?,
    val edges: Map<Int, FloatArray>,
) {
    // Resolve the complete chain before moving anything. A hidden outer scroller
    // must not let an inner view move under a closed dialog or a retired route.
    fun steps(scene: SceneState, root: Int, settled: Boolean = false): List<ListStep> {
        val row = scene.nodes[id] ?: return emptyList()
        if (row.generation != generation || row.width <= 0f || row.height <= 0f) return emptyList()
        val margin = edges[id]
        var x = row.x - (margin?.get(3) ?: 0f)
        var y = row.y - (margin?.get(0) ?: 0f)
        val width = (row.width + row.x - x + (margin?.get(1) ?: 0f)).coerceAtLeast(0f)
        val height = (row.height + row.y - y + (margin?.get(2) ?: 0f)).coerceAtLeast(0f)
        val steps = ArrayList<ListStep>()
        val attached = scene.walkScrollChain(row, root) { node ->
            if (node !== row) {
                if (node.isScrollable && (offset == null || steps.isEmpty())) {
                    if (node.width <= 0f || node.height <= 0f) return emptyList()
                    val padding = edges[node.id]
                    val across = node.canScrollX && !node.canScrollY
                    val left = when {
                        offset == null -> aligned(node.scrollX, node.width, x, x + width,
                            padding?.get(3) ?: 0f, padding?.get(1) ?: 0f, inline)
                        across -> x + offset
                        else -> node.scrollX
                    }.coerceIn(0f, node.maxScrollX)
                    val top = when {
                        offset == null -> aligned(node.scrollY, node.height, y, y + height,
                            padding?.get(0) ?: 0f, padding?.get(2) ?: 0f, block)
                        across -> node.scrollY
                        else -> y + offset
                    }.coerceIn(0f, node.maxScrollY)
                    steps.add(ListStep(node, left, top))
                    // On the last frame the inner scrollers have already landed.
                    // Measurements can shift the row under their settled offsets.
                    x -= if (settled) node.scrollX else left
                    y -= if (settled) node.scrollY else top
                }
                x += node.x
                y += node.y
            }
        }
        return if (attached) steps else emptyList()
    }

    fun landing(scene: SceneState, root: Int, owner: Int, gen: Int): ListLanding = {
        steps(scene, root, settled = true).firstOrNull { it.owner.id == owner && it.owner.generation == gen }?.let {
            it.left to it.top
        }
    }
}

internal fun SceneState.revealRows(
    buf: ByteBuffer,
    fingerDown: Boolean,
    dragId: Int,
    reportDrag: (SceneNode) -> Unit,
    glideId: Int,
    stopGlide: () -> Unit,
    root: Int = 0,
    move: (SceneNode, Float, Float, ListLanding?) -> Unit,
) {
    var edges = HashMap<Int, FloatArray>()
    while (buf.hasRemaining()) {
        val id = buf.int
        val kind = buf.int
        if (kind == 0) {
            edges[id] = FloatArray(4) { buf.int / 64f }
            continue
        }
        val block = buf.int
        val inline = buf.int
        val smooth = buf.int == 1
        buf.int
        val row = nodes[id]
        if (row != null) {
            val reveal = RowReveal(id, row.generation, block, inline, if (kind == 2) Float.fromBits(block) else null, edges)
            // The new destination can be exactly where a previous glide is passing.
            val steps = reveal.steps(this, root).filter { step ->
                val moving = step.left != step.owner.scrollX || step.top != step.owner.scrollY
                if (!moving && step.owner.id == glideId) stopGlide()
                moving
            }
            for ((owner, left, top) in steps) {
                if (owner.id == dragId) {
                    reportDrag(owner)
                    break
                }
                // One OverScroller drives the canvas. Finish inner moves before
                // animating the outermost move, which depends on their endpoints.
                val animate = smooth && !fingerDown && !buf.hasRemaining() && owner === steps.last().owner
                val landing = if (animate) reveal.landing(this, root, owner.id, owner.generation) else null
                move(owner, left, top, landing)
            }
        }
        edges = HashMap()
    }
}

internal fun startListScroll(scroller: OverScroller, node: SceneNode, x: Float, y: Float, density: Float) {
    // The old rows may already be gone. Animate the approach inside the new window.
    node.scrollX = node.scrollX.coerceIn(x - node.width / 4f, x + node.width / 4f)
    node.scrollY = node.scrollY.coerceIn(y - node.height / 4f, y + node.height / 4f)
    val sx = (node.scrollX * density).roundToInt()
    val sy = (node.scrollY * density).roundToInt()
    scroller.startScroll(sx, sy, (x * density).roundToInt() - sx, (y * density).roundToInt() - sy)
}

// A new window can remove the destination row while its owner stays visible.
internal fun SceneState.glideOwner(hit: CanvasHitResult?, id: Int, root: Int): SceneNode? =
    nodes[id]?.takeIf { hit?.live(this, id) == true && canReplayScroll(it, root) }
