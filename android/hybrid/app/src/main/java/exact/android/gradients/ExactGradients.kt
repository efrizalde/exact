package exact.android

import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import java.nio.ByteBuffer

internal const val EXACT_GRADIENTS_ENABLED: Boolean = true

/** A scene keeps one shader per gradient at its last painted size. */
internal class ExactGradients {
    private class Entry(
        val startX: Float,
        val startY: Float,
        val endX: Float,
        val endY: Float,
        val positions: FloatArray,
        val colors: IntArray,
        val isOpaque: Boolean,
    ) {
        val painted = colors.any { (it ushr 24) != 0 }
        var cachedShader: LinearGradient? = null
        var cachedW: Float = -1f
        var cachedH: Float = -1f

        fun changesCoverage(previous: Entry?): Boolean =
            isOpaque != (previous?.isOpaque == true) || painted != (previous?.painted == true)

        fun sameSpec(other: Entry): Boolean =
            startX == other.startX &&
                startY == other.startY &&
                endX == other.endX &&
                endY == other.endY &&
                positions.contentEquals(other.positions) &&
                colors.contentEquals(other.colors)

        fun shaderFor(wPx: Float, hPx: Float): LinearGradient {
            val existing = cachedShader
            if (existing != null && cachedW == wPx && cachedH == hPx) return existing
            val created = LinearGradient(
                startX * wPx,
                startY * hPx,
                endX * wPx,
                endY * hPx,
                colors,
                positions,
                Shader.TileMode.CLAMP,
            )
            cachedShader = created
            cachedW = wPx
            cachedH = hPx
            return created
        }
    }

    private var entries = HashMap<Int, Entry>(16)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }

    fun clear() {
        entries.clear()
        paint.shader = null
    }

    fun removeNode(id: Int) {
        entries.remove(id)
    }

    fun hasGradient(id: Int): Boolean = entries.containsKey(id)

    fun isOpaque(id: Int): Boolean = entries[id]?.isOpaque == true

    fun isPainted(id: Int): Boolean = entries[id]?.painted == true

    internal fun paintFor(id: Int, wPx: Float, hPx: Float): Paint? {
        if (wPx <= 0f || hPx <= 0f) return null
        val entry = entries[id] ?: return null
        paint.shader = entry.shaderFor(wPx, hPx)
        return paint
    }

    // A whole scene can reuse unchanged shaders. An omitted table means it has no gradients.
    fun applyTail(buf: ByteBuffer, scene: SceneState, whole: Boolean): Boolean {
        if (buf.remaining() < 4 || buf.getInt(buf.position()) != GRADIENT_TAIL_MAGIC) {
            if (whole) clear()
            return false
        }
        buf.int
        check(buf.remaining() >= 9) { "truncated EXGR gradient tail header" }
        val flags = buf.get().toInt() and 0xFF
        check(flags == (if (whole) 1 else 0)) { "invalid EXGR flags $flags for whole=$whole" }
        val remCount = buf.int
        check(remCount >= 0 && remCount <= buf.remaining() / 4) {
            "truncated EXGR removals: count=$remCount remaining=${buf.remaining()}"
        }
        val removed = IntArray(remCount) { buf.int }
        check(buf.remaining() >= 4) { "truncated EXGR upsert count" }
        val upsertCount = buf.int
        check(upsertCount >= 0 && upsertCount <= buf.remaining() / MIN_UPSERT_BYTES) {
            "truncated EXGR upserts: count=$upsertCount remaining=${buf.remaining()}"
        }
        val upsertIds = IntArray(upsertCount)
        val upsertEntries = arrayOfNulls<Entry>(upsertCount)
        for (i in 0 until upsertCount) {
            check(buf.remaining() >= 21) { "truncated EXGR upsert header at index $i" }
            upsertIds[i] = buf.int
            val sx = readFinite(buf)
            val sy = readFinite(buf)
            val ex = readFinite(buf)
            val ey = readFinite(buf)
            val stopCount = buf.get().toInt() and 0xFF
            check(stopCount in 2..MAX_STOPS) { "invalid EXGR stop count $stopCount" }
            check(buf.remaining() >= stopCount * 8) {
                "truncated EXGR stops: count=$stopCount remaining=${buf.remaining()}"
            }
            val positions = FloatArray(stopCount)
            val colors = IntArray(stopCount)
            var prevAt = 0f
            var allOpaque = true
            for (s in 0 until stopCount) {
                val at = readFinite(buf)
                check(at in 0f..1f && at >= prevAt) { "invalid EXGR stop position $at (prev=$prevAt)" }
                prevAt = at
                val argb = buf.int
                positions[s] = at
                colors[s] = argb
                if ((argb ushr 24) != 0xFF) allOpaque = false
            }
            upsertEntries[i] = Entry(sx, sy, ex, ey, positions, colors, allOpaque)
        }

        val next = if (whole) HashMap<Int, Entry>(upsertCount) else entries
        var coverageChanged = false
        for (id in removed) {
            val prev = next.remove(id) ?: continue
            scene.markEnclosingRowDirty(id)
            if (prev.painted) coverageChanged = true
        }
        for (i in 0 until upsertCount) {
            val id = upsertIds[i]
            val incoming = upsertEntries[i]!!
            val prev = entries[id]
            if (prev != null && prev.sameSpec(incoming)) {
                if (whole) next[id] = prev
            } else {
                next[id] = incoming
                scene.markEnclosingRowDirty(id)
                if (incoming.changesCoverage(prev)) coverageChanged = true
            }
        }
        entries = next
        if (coverageChanged && scene.trackAccessibilityChanges) {
            scene.axTopologyChanged = true
        }
        return coverageChanged
    }

    private companion object {
        const val GRADIENT_TAIL_MAGIC = 0x45584752
        const val MAX_STOPS = 16
        const val MIN_UPSERT_BYTES = 4 + 16 + 1 + 2 * 8

        fun readFinite(buf: ByteBuffer): Float {
            val v = buf.float
            check(v.isFinite()) { "non-finite EXGR gradient value" }
            return v
        }
    }
}
