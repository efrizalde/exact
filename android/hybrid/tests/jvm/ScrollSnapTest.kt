package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder

internal fun testScrollSnap() {
    val scene = SceneState()
    val buf = ByteBuffer.allocate(512).order(ByteOrder.LITTLE_ENDIAN)
    fun applyDelta() {
        repeat(4) { buf.putInt(0) }
        scene.applyDelta(buf.array().copyOf(buf.position()))
        buf.clear()
    }
    buf.putLong(1).putInt(1).put(1).putInt(1).putInt(1).putInt(0).putInt(0).putInt(4)
    fun geometry(id: Int, parent: Int, x: Float, bits: Int) {
        val port = id == 1
        val mask = MASK_GEOM or MASK_META_STR
        buf.putInt(id).put((if (port) mask or MASK_SCROLL else mask).toByte())
        buf.putInt(1).put((if (port) KIND_SCROLL else KIND_BOX).toByte()).put(ROLE_NONE.toByte())
        buf.putInt(if (port) FLAG_SCROLLS else 0).putInt(parent)
        buf.putFloat(x).putFloat(0f).putFloat(240f).putFloat(120f).put(bits.toByte())
    }
    fun metadata() {
        repeat(4) { buf.putInt(0) }
        buf.put(0)
    }
    geometry(1, 0, 0f, 32)
    buf.put(1).put(1)
    repeat(4) { buf.putFloat(0f) }
    buf.putFloat(720f).putFloat(480f).putFloat(Float.POSITIVE_INFINITY).putFloat(Float.NEGATIVE_INFINITY)
    metadata()
    repeat(3) { i ->
        geometry(i + 2, 1, i * 240f, 64)
        buf.putInt(1).put(1).put(0).putFloat(i * 240f).putFloat(0f).putFloat(240f).putFloat(120f)
        metadata()
    }
    applyDelta()
    val rail = scene.nodes.getValue(1)
    val density = 675f / 240f
    val scroller = android.widget.OverScroller(null)
    fun release(px: Int, velocity: Float, expected: Int) {
        rail.moveScroll(px / density, 32f)
        val moving = scroller.releaseScroll(scene, rail, true, velocity, 140, density)
        val end = if (moving) scroller.finalX else px
        requireHybridEquals(expected, end, "release at $px with velocity $velocity")
        if (moving) check(scroller.finalY == 90)
    }
    release(453, 0f, 675)
    release(242, 0f, 0)
    release(242, 800f, 675)
    release(940, 1200f, 1350)
    release(675, 0f, 675)
    check(scene.snapTarget(rail, false, 70f) == 70f)
    rail.moveScroll(120f, 32f)
    check(scroller.releaseScroll(scene, rail, true, 0f, 140, density))
    check(scroller.finalX == 0) // Exact tie at half a pixel.

    buf.putLong(2).putInt(1).put(0).putInt(1).putInt(1).putInt(1).putInt(3).putInt(0).putInt(0)
    applyDelta()
    release(453, 0f, 0)
    buf.putLong(3).putInt(1).put(0).putInt(1).putInt(1).putInt(0).putInt(0).putInt(1)
    geometry(1, 0, 0f, 0)
    buf.putFloat(720f).putFloat(480f).putFloat(Float.POSITIVE_INFINITY).putFloat(Float.NEGATIVE_INFINITY)
    metadata()
    applyDelta()
    release(453, 0f, 453)
    release(242, 800f, 442)

    // The 120-point port has 90 points left after padding, so proximity reaches 30 points.
    buf.put(2).put(0).putFloat(10f).putFloat(0f).putFloat(20f).putFloat(0f)
    buf.flip()
    scene.readSnap(1, 32, buf)
    fun area(owner: Int, align: Int, height: Float) {
        buf.clear()
        buf.putInt(owner).put(0).put(align.toByte()).putFloat(0f).putFloat(200f).putFloat(20f).putFloat(height)
        buf.flip()
        scene.readSnap(2, 64, buf)
    }
    area(1, 3, 30f)
    rail.moveScroll(12f, 130f)
    check(scroller.releaseScroll(scene, rail, false, 0f, 50, 1f))
    check(scroller.finalY == 160 && scroller.finalX == 12)
    check(scene.snapTarget(rail, false, 129f) == 129f)
    area(1, 2, 30f)
    check(scene.snapTarget(rail, false, 140f) == 130f)
    area(1, 1, 150f)
    check(scene.snapTarget(rail, false, 210f) == 210f)
    check(scene.snapTarget(rail, false, 260f) == 250f)
    area(4, 1, 150f)
    check(scene.snapTarget(rail, false, 260f) == 260f)
}
