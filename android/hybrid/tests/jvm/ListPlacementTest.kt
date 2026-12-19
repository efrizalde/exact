package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Replay whole and incremental publications through the production decoder. */
object ListPlacementTest {
    private class Trace {
        val scene = SceneState()
        val reports = mutableListOf<ListReport>()
        val writes = mutableListOf<Float>()
        val node get() = scene.nodes.getValue(7)
        var generation = 3
        var extent = 800f
        var viewport = 200f

        init {
            scene.placements.attach({ reports.add(it) }) { writes.add(it.scrollY) }
        }

        fun publish(
            sequence: Int = 0, run: Int = 0, total: Float = 0f, epoch: Int = 0,
            mounted: Boolean = true, renewed: Boolean = false, requestsOnly: Boolean = false,
            top: Float? = null, quietHi: Float = Float.POSITIVE_INFINITY,
            revision: Long = scene.revision + 1, beforeCommit: () -> Unit = {},
        ) {
            val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(revision).putInt(1).put((if (requestsOnly) 0 else 1).toByte())
            if (mounted) buf.putInt(1).putInt(7) else buf.putInt(0)
            buf.putInt(0)
            if (renewed) buf.putInt(1).putInt(7) else buf.putInt(0)
            if (mounted && !requestsOnly) {
                buf.putInt(1).putInt(7).put((MASK_GEOM or MASK_SCROLL).toByte())
                buf.putInt(generation).put(KIND_SCROLL.toByte()).put(0.toByte())
                buf.putInt(FLAG_SCROLLS).putInt(0)
                buf.putFloat(0f).putFloat(0f).putFloat(320f).putFloat(viewport).put(if (top == null) 0.toByte() else 8.toByte())
                if (top != null) buf.putFloat(top)
                buf.putFloat(320f).putFloat(extent)
                buf.putFloat(Float.NEGATIVE_INFINITY).putFloat(quietHi)
            } else {
                buf.putInt(0)
            }
            repeat(4) { buf.putInt(0) }
            buf.put("EXLP".toByteArray())
            if (mounted) {
                buf.putInt(1).putInt(7).putInt(generation).putInt(sequence)
                if (sequence != 0) {
                    buf.putInt(epoch).putInt(if (run == 0) 0 else 1).putInt(run).putFloat(total)
                }
            } else {
                buf.putInt(0)
            }
            scene.applyDelta(buf.array().copyOf(buf.position()))
            beforeCommit()
            scene.placements.commit(scene)
        }

        fun begin(token: Any) = scene.placements.begin(scene, 7, token)
        fun rest(token: Any) = scene.placements.rest(scene, 7, token)
        fun answers() = reports.filter { it.sequence != null && it.sequence != 0 }
    }

    @JvmStatic
    fun main(args: Array<String>) {
        with(Trace()) {
            publish(1)
            reports.clear()
            val drag = Any()
            begin(drag)
            rest(drag)
            check(reports.none { it.completed }) { "pulling against the end fired scrollend" }
            check(reports.single { it.sequence == null }.offset == 600f)
            begin(drag)
            for (y in listOf(590f, 600f)) {
                node.scrollY = y
                check(scene.placements.move(scene, node, false))
            }
            rest(drag)
            check(reports.single { it.completed }.offset == 600f)
        }

        for (renewed in listOf(false, true)) with(Trace()) {
            publish()
            val drag = Any()
            begin(drag)
            node.scrollY = 15f
            check(scene.placements.move(scene, node, false))
            scene.resetOnDecodeFailure()
            rest(drag)
            publish(1, 1, 40f, renewed = renewed)
            check(node.scrollY == if (renewed) 40f else 55f) {
                "recovery left the finished drag holding a correction"
            }
            check(answers().single().epoch == if (renewed) 0 else 1)
            check(reports.count { it.completed } == if (renewed) 0 else 1)
        }

        with(Trace()) {
            publish(top = 800f)
            reports.clear()
            publish(top = 900f)
            check(reports.singleOrNull()?.offset == 600f) {
                "a changed top clamped to the same end lost its report"
            }
            reports.clear()
            publish(top = 900f)
            check(reports.isEmpty())
        }

        with(Trace()) {
            publish(top = 0f)
            val drag = Any()
            begin(drag)
            reports.clear()
            publish(top = 500f, quietHi = 100f)
            check(reports.singleOrNull()?.let { it.live && it.offset == 500f } == true) {
                "the held finger hid a window change: $reports"
            }
            rest(drag)
            publish(requestsOnly = true, revision = scene.revision)
            check(!scene.wroteScroll(7, false)) { "a tail loan repeated the vertical write" }
        }

        with(Trace()) {
            publish(top = 0f)
            reports.clear()
            publish(top = 500f, quietHi = 100f)
            check(scene.queueScrollWrites(null, 0) == null) { "a placed list queued a second scroll report" }
            check(reports.singleOrNull()?.offset == 500f) { "the app moved without a window report: $reports" }
            reports.clear()
            publish(top = 500f)
            check(reports.isEmpty()) { "an unchanged request sent another report" }
            val drag = Any()
            begin(drag)
            node.scrollY = 350f
            rest(drag)
            scene.resetOnDecodeFailure()
            publish(top = 500f) {
                check(node.scrollY == 350f) { "a native view saw the old request before commit" }
            }
            check(node.scrollY == 350f && !scene.wroteScroll(7, false)) { "recovery replayed an unchanged request" }
        }

        with(Trace()) {
            publish(top = 120f)
            val drag = Any()
            begin(drag)
            node.scrollY = 350f
            extent = 250f
            publish(top = 120f)
            check(node.scrollY == 350f) { "an unchanged request clamped a live drag" }
            publish(top = 600f)
            check(node.scrollY == 50f) { "a new request escaped the measured range" }
            rest(drag)
            scene.resetOnDecodeFailure()
            publish(top = 25f)
            check(node.scrollY == 25f) { "recovery replaced the new request with the previous offset" }
        }

        with(Trace()) {
            extent = 0f
            publish()
            extent = 160f
            publish(1)
            check(writes.isEmpty() && answers().single().offset == 0f)
            extent = 800f
            publish(2)
            viewport = 175f
            publish(3)
            publish(3)
            publish(2)
            check(writes == listOf(600f, 625f))
            check(answers().map { it.sequence } == listOf(1, 2, 3))
            val count = reports.size
            publish()
            publish()
            check(reports.size == count)
        }

        with(Trace()) {
            publish(Int.MAX_VALUE, 1, 15f)
            publish(Int.MIN_VALUE, 1, 20f, requestsOnly = true)
            publish(requestsOnly = true)
            publish(Int.MAX_VALUE, 1, 15f, requestsOnly = true)
            check(writes == listOf(15f, 20f) && answers().size == 2)
        }

        with(Trace()) {
            publish()
            val drag = Any()
            begin(drag)
            node.quietLo = 0f
            node.quietHi = 100f
            node.scrollY = 120f
            check(scene.placements.move(scene, node, false))
            val first = reports.last()
            check(first.live && first.offset == 120f)
            node.scrollY = 300f
            check(scene.placements.move(scene, node, false))
            check(reports.last() === first)
            scene.placements.delivered(scene, first)
            val latest = reports.last()
            check(latest.live && latest.offset == 300f)
            rest(drag)
            val settled = reports.size
            scene.placements.delivered(scene, latest)
            check(reports.size == settled)
        }

        for (delivered in listOf(false, true)) with(Trace()) {
            publish()
            node.scrollY = 100f
            if (delivered) {
                publish(1, 5, 20f)
                publish(1, 5, 20f)
            }
            publish(2, 5, 35f, requestsOnly = true)
            publish(1, 5, 20f)
            check(node.scrollY == 135f && answers().last().applied == 35f)
            publish(3, 5, 31.25f)
            check(node.scrollY == 131.25f)
            publish()
            publish(4, 6, 10f)
            check(node.scrollY == 141.25f)
            publish(5, 7, -200f)
            val clamped = answers().last()
            check(clamped.applied == -200f && clamped.offset == 0f && !clamped.cancelled)
            check(reports.last().sequence == null && reports.last().offset == 0f)
        }

        with(Trace()) {
            publish(1)
            val first = Any()
            begin(first)
            node.scrollY = 598f
            check(scene.placements.move(scene, node, false))
            check(reports.last().sequence == 0)
            publish(2)
            check(answers().last().cancelled && node.scrollY == 598f)
            publish(3, 1, 20f)
            val second = Any()
            begin(second)
            publish(4, 1, 35f)
            publish(3, 1, 20f)
            rest(first)
            check(writes == listOf(600f))
            node.scrollY = 500f
            check(scene.placements.move(scene, node, false))
            rest(second)
            check(writes == listOf(600f, 535f))
            val last = reports.takeLast(4)
            check(last[0].completed && last[0].offset == 500f)
            check(last[1].sequence == 0 && last[1].epoch == 2)
            check(last[2].sequence == 4 && last[2].applied == 35f)
            check(last[3].sequence == null && last[3].offset == 535f)
            rest(second)
            check(reports.takeLast(4) == last)
        }

        with(Trace()) {
            publish()
            val drag = Any()
            begin(drag)
            publish(1, 1, 20f)
            node.scrollY = 201f
            rest(drag)
            check(answers().single().cancelled && writes.isEmpty())
            begin(drag)
            publish(2, 2, 35f)
            publish()
            rest(drag)
            check(writes.isEmpty() && answers().size == 1)
            begin(drag)
            extent = 250f
            publish(3, 3, 20f)
            check(node.scrollY == 201f && writes.isEmpty())
            rest(drag)
            check(answers().last().offset == 50f && writes == listOf(50f))
            begin(drag)
            publish(4, 4, -10f)
            publish(mounted = false)
            generation++
            publish(1)
            rest(drag)
            val fresh = answers().last()
            check(fresh.sequence == 1 && fresh.generation == generation && fresh.epoch == 0)
            check(!fresh.cancelled && node.scrollY == 50f)
            begin(drag)
            publish(2, 1, -30f)
            generation++
            publish(1, 1, 12f)
            rest(drag)
            check(node.scrollY == 12f && answers().last().epoch == 0)
        }

        with(Trace()) {
            publish(1)
            val drag = Any()
            begin(drag)
            extent = 250f
            publish(2)
            check(node.scrollY == 600f && writes == listOf(600f))
            check(answers().last().cancelled && answers().last().offset == 50f)
            rest(drag)
            check(node.scrollY == 50f && writes == listOf(600f, 50f))
            check(reports.last().offset == 50f && reports.last().maximum == 50f)
        }

        with(Trace()) {
            publish(1, 1, 20f)
            scene.resetOnDecodeFailure()
            publish(1, 1, 20f)
            check(node.scrollY == 20f && answers().size == 1 && writes == listOf(20f))
            val drag = Any()
            begin(drag)
            publish(2, 1, 35f)
            publish(1, 1, 12f, renewed = true)
            rest(drag)
            check(node.scrollY == 12f && answers().last().epoch == 0)
            check(writes == listOf(20f, 12f))
        }

        // A placement can synchronously reveal a focused field during recovery.
        with(Trace()) {
            publish()
            scene.resetOnDecodeFailure()
            scene.placements.attach({ reports.add(it) }) {
                writes.add(it.scrollY)
                it.scrollY = 60f
                scene.placements.move(scene, it, true)
            }
            publish(1, 1, 20f)
            check(reports.count { it.completed } == 1) { "the field reveal never reported rest" }
            check(answers().size == 1 && answers().single().offset == 20f)
            check(reports.last().offset == 60f)
        }

        // A sheet can stop a fling before commit. The new top revokes the correction.
        with(Trace()) {
            publish(top = 0f)
            val fling = Any()
            begin(fling)
            publish(1, 1, 20f, top = 0f)
            check(node.scrollY == 0f && writes.isEmpty())
            publish(top = 100f) { rest(fling) }
            check(node.scrollY == 100f && writes.isEmpty()) {
                "a fling stopped before commit applied a revoked correction: ${node.scrollY} $writes"
            }
            check(answers().none { !it.cancelled }) { "a revoked correction was answered as applied" }
        }

        with(Trace()) {
            publish()
            val malformed = ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN)
                .put("EXLP".toByteArray()).putInt(1).putInt(7).putInt(generation).putInt(1)
            malformed.rewind()
            check(runCatching { scene.placements.read(scene, malformed) }.isFailure)
            check(answers().isEmpty() && writes.isEmpty())
        }
    }
}
