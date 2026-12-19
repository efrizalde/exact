package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder

internal fun testListReveals(emptyScene: () -> ByteBuffer) {
    fun commands(vararg rows: IntArray): ByteBuffer {
        val buf = emptyScene().putInt(0x45585256).putInt(rows.size)
        for (row in rows) for (value in row) buf.putInt(value)
        return checkNotNull(SceneState().applyDelta(buf.array().copyOf(buf.position())))
    }
    val focus = intArrayOf(7, 3, 0, 0, 0, 0)
    val blur = intArrayOf(0, 4, 0, 0, 0, 0)
    val margin = intArrayOf(2, 0, 64, 0, 0, 0)
    val reveal = intArrayOf(2, 1, 0, 3, 1, 0)
    val mixed = commands(blur, margin, reveal, focus, reveal, blur)
    check(mixed.blursSurface(0, 0)) { "dismiss must not restore a blurred page field" }
    check(!mixed.blursSurface(0, 7)) { "a dialog blur must leave the page restoration intact" }
    check(commands(reveal, blur, focus).blursSurface(7, 7)) { "a blur may follow a reveal" }
    check(!commands(reveal, focus).blursSurface(7, 7)) { "focus alone must not cancel restoration" }
    val order = mutableListOf<Int>()
    val finalBatches = mutableListOf<Boolean>()
    mixed.applyFieldCommands({ batch, finalBatch ->
        finalBatches.add(finalBatch)
        while (batch.hasRemaining()) {
            order.add(batch.int)
            batch.position(batch.position() + 20)
        }
    }, { order.add(it) })
    requireHybridEquals(listOf(0, 2, 2, 7, 2, 0), order, "field commands around list reveals")
    requireHybridEquals(listOf(false, true), finalBatches, "only the last reveal can glide")
    check(!mixed.hasRemaining())
    requireThrows("missing editor") { commands(focus, intArrayOf(0, 3, 0, 0, 0, 0)) }
    requireThrows("targeted blur") { commands(intArrayOf(7, 4, 0, 0, 0, 0)) }
    requireThrows("invalid field command padding") { commands(intArrayOf(7, 3, 1, 0, 0, 0)) }
    testListRevealMoves { commands(*it) }
    testSheetRevealMoves { commands(*it) }
    requireThrows("truncated reveal") { commands(intArrayOf(2, 1, 0)) }
    requireThrows("invalid offset") { commands(intArrayOf(2, 2, Float.NaN.toBits(), 0, 0, 0)) }
    testListRevealScrollWrites()
}

private fun testListRevealMoves(commands: (Array<out IntArray>) -> ByteBuffer) {
    val scene = SceneState()
    val list = SceneNode(1).apply {
        flags = FLAG_SCROLLS
        width = 300f
        height = 350f
        contentHeight = 1500f
        children = intArrayOf(2)
    }
    scene.nodes[1] = list
    scene.roots = intArrayOf(1)
    val row = SceneNode(2).apply {
        parentId = 1
        y = 1000f
        height = 250f
        width = 300f
    }
    scene.nodes[2] = row
    val moves = mutableListOf<Pair<Float, Boolean>>()
    val owners = mutableListOf<Int>()
    var landing: ListLanding? = null
    val reports = mutableListOf<Int>()
    var stops = 0
    fun run(vararg rows: IntArray, finger: Boolean = false, drag: Int = 0, glide: Int = 0) {
        scene.revealRows(commands(rows), finger, drag, { reports.add(it.id) }, glide, { stops++ }) { owner, x, y, end ->
            check(x == 0f)
            moves.add(y to (end != null))
            owners.add(owner.id)
            landing = end
            owner.scrollY = y
        }
    }
    fun align(block: Int, smooth: Int = 0) = intArrayOf(2, 1, block, 3, smooth, 0)
    requireThrows("invalid alignment") { commands(arrayOf(align(4))) }
    run(align(0, 1))
    requireHybridEquals(1000f to true, moves.single(), "smooth chapter five")
    val firstEnd = checkNotNull(landing)
    row.y = 750.125f
    requireHybridEquals(0f to 750.125f, firstEnd(), "settle at the measured row, without pixel rounding")
    row.y = 750f
    run(align(0))
    requireHybridEquals(750f to false, moves.last(), "instant chapter four")
    run(align(3))
    run(align(0), glide = 3)
    requireHybridEquals(0, stops, "stationary row leaves another glide alone")
    run(align(0, 1), glide = 1)
    requireHybridEquals(1, stops, "a replacement at the current position stops the previous glide")
    requireHybridEquals(2, moves.size, "aligned rows need no new move")
    run(align(1, 1), align(2))
    requireHybridEquals(listOf(700f to false, 650f to false), moves.takeLast(2), "ordered alignment")
    run(intArrayOf(2, 2, (-7f).toBits(), 0, 0, 0))
    requireHybridEquals(743f to false, moves.last(), "signed offset")
    run(intArrayOf(1, 0, 20 * 64, 0, 0, 0), intArrayOf(2, 0, 5 * 64, 0, 0, 0), align(0))
    requireHybridEquals(725f to false, moves.last(), "scroll padding and row margin")
    row.y = 1250f
    run(align(0))
    requireHybridEquals(1150f to false, moves.last(), "last chapter clamps to the extent")
    val count = moves.size
    row.y = 0f
    list.flags = FLAG_SCROLLS or FLAG_COVERED
    run(align(0))
    list.flags = FLAG_SCROLLS
    row.inert = true
    run(align(0))
    scene.nodes.remove(row.id)
    run(align(0))
    requireHybridEquals(count, moves.size, "no reveal of covered, inert or removed rows")
    scene.nodes[2] = row
    row.inert = false
    row.y = 1000f
    list.scrollY = 0f
    list.y = 500f
    list.parentId = 3
    val outer = SceneNode(3).apply {
        flags = FLAG_SCROLLS
        width = 300f
        height = 400f
        contentHeight = 2000f
        children = intArrayOf(1)
    }
    scene.roots = intArrayOf(3)
    run(align(0, 1))
    scene.nodes[3] = outer
    for (flag in listOf(FLAG_DIALOG_ROOT, FLAG_COVERED)) {
        outer.flags = FLAG_SCROLLS or flag
        run(align(0, 1))
    }
    outer.flags = FLAG_SCROLLS
    outer.inert = true
    run(align(0, 1))
    outer.inert = false
    outer.opacity = 0f
    run(align(0, 1))
    outer.opacity = 1f
    requireHybridEquals(count, moves.size, "an unavailable ancestor prevents even the inner move")
    run(align(0, 1), finger = true, drag = 1)
    requireHybridEquals(listOf(1), reports, "drag restores its own virtual window")
    requireHybridEquals(count, moves.size, "no reveal fights the drag")
    run(align(0, 1), finger = true)
    requireHybridEquals(listOf(1000f to false, 500f to false), moves.takeLast(2), "touch keeps the scroller")
    list.scrollY = 0f
    outer.scrollY = 0f
    run(align(0, 1))
    requireHybridEquals(listOf(1, 3), owners.takeLast(2), "inner scroll precedes outer")
    requireHybridEquals(listOf(1000f to false, 500f to true), moves.takeLast(2), "only outer scroll glides")
    val end = checkNotNull(landing)
    list.y = 525.25f
    requireHybridEquals(0f to 525.25f, end(), "landing follows the measured list")
    row.y += 15f
    requireHybridEquals(0f to 540.25f, end(), "landing uses the settled inner offset")
    // A vertical row can also reveal its list inside a horizontal strip.
    list.x = 450f
    outer.contentWidth = 1200f
    outer.reportsScrollX = true
    val offsets = mutableListOf<Float>()
    scene.revealRows(commands(arrayOf(align(0))), false, 0, {}, 0, {}) { owner, x, y, _ ->
        if (owner.moveScroll(x, y)) offsets.add(owner.reportOffset)
    }
    requireHybridEquals(listOf(1015f, 450f), offsets, "each owner reports its own axis")
    outer.reportsScrollX = false
    outer.flags = FLAG_SCROLLS or FLAG_COVERED
    check(end() == null)
    outer.flags = FLAG_SCROLLS
    outer.opacity = 0f
    check(end() == null)
    outer.opacity = 1f
    outer.generation++
    check(end() == null)
    outer.generation--
    row.generation++
    check(end() == null)
    val pending = linkedMapOf(
        4 to (0 to false), 2 to (row.generation to false),
        1 to (list.generation to false), 3 to (outer.generation to false),
    )
    check(scene.takePendingScroll(pending, 0) === list)
    check(scene.takePendingScroll(pending, 0) === outer)
    check(pending.isEmpty())
    // The row changed, but its visible owner still owes the offset it reached.
    val hit = CanvasHitResult().apply { trackScroll(outer, end) }
    check(scene.glideOwner(hit, outer.id, 0) === outer)
    outer.generation++
    check(scene.glideOwner(hit, outer.id, 0) == null)
    outer.generation--
    pending[3] = outer.generation to false
    val deferred = pending.nextDeferred(1, list.generation, false, 3, defer = false)
    requireHybridEquals(1, deferred, "an immediate report preserves the other owner's quiet drag")
    check(pending.isEmpty())
    requireHybridEquals(0, pending.nextDeferred(deferred, list.generation, false, 1, defer = false), "settle clears its own drag")
    requireHybridEquals(3, pending.nextDeferred(1, list.generation, false, 3, defer = true), "another deferred report queues the old owner")
    check(scene.takePendingScroll(pending, 0) === list)
    outer.reportsScrollX = true
    pending.nextDeferred(3, outer.generation, true, 1, defer = true)
    check(scene.takePendingScroll(pending, 0) === outer)
    pending.nextDeferred(3, outer.generation, true, 1, defer = true)
    outer.reportsScrollX = false
    check(scene.takePendingScroll(pending, 0) == null && pending.isEmpty())
    fun checkHiddenOwner() {
        pending[1] = list.generation to false
        check(!scene.canReplayScroll(list, 0))
        check(scene.takePendingScroll(pending, 0) == null && pending.isEmpty())
    }
    outer.flags = FLAG_SCROLLS or FLAG_COVERED
    checkHiddenOwner()
    outer.flags = FLAG_SCROLLS or FLAG_DIALOG_ROOT
    checkHiddenOwner()
    check(scene.canReplayScroll(list, outer.id))
    outer.flags = FLAG_SCROLLS
    outer.opacity = 0f
    checkHiddenOwner()
    outer.opacity = 1f
    outer.inert = true
    checkHiddenOwner()
    outer.inert = false
    scene.roots = intArrayOf()
    checkHiddenOwner()
    scene.roots = intArrayOf(3)
    check(scene.canReplayScroll(list, 0))
    pending[1] = list.generation to false
    list.generation++
    check(scene.takePendingScroll(pending, 0) == null && pending.isEmpty())
}

// An open sheet is its own render root. Only that root may move its scroller.
private fun testSheetRevealMoves(commands: (Array<out IntArray>) -> ByteBuffer) {
    val scene = SceneState()
    scene.nodes[1] = SceneNode(1).apply {
        flags = FLAG_SCROLLS
        width = 300f
        height = 600f
        contentHeight = 2000f
    }
    val sheet = SceneNode(5).apply {
        flags = FLAG_SCROLLS or FLAG_DIALOG_ROOT
        width = 300f
        height = 400f
        contentHeight = 1500f
        children = intArrayOf(6)
    }
    scene.nodes[5] = sheet
    val row = SceneNode(6).apply {
        parentId = 5
        y = 1000f
        width = 300f
        height = 100f
    }
    scene.nodes[6] = row
    scene.roots = intArrayOf(1, 5)
    val moves = mutableListOf<Triple<Int, Float, Boolean>>()
    var landing: ListLanding? = null
    fun run(root: Int, smooth: Int = 0) {
        val reveal = commands(arrayOf(intArrayOf(6, 1, 0, 3, smooth, 0)))
        scene.revealRows(reveal, false, 0, {}, 0, {}, root = root) { owner, x, y, end ->
            check(x == 0f)
            moves.add(Triple(owner.id, y, end != null))
            landing = end
            owner.scrollY = y
        }
    }
    run(root = 0)
    run(root = 0, smooth = 1)
    requireHybridEquals(0, moves.size, "the page cannot scroll an open sheet")
    val top = ByteBuffer.allocate(4).putFloat(0, 120f)
    sheet.applyScrollBounds(null, scene.readScrollRequest(sheet, 8, top), deferY = false)
    val pending = checkNotNull(scene.queueScrollWrites(null, sheet.id))
    run(root = 5)
    requireHybridEquals(1, moves.size, "the sheet received its reveal")
    requireHybridEquals(Triple(5, 1000f, false), moves.single(), "the active sheet reveals its row")
    requireHybridEquals(1000f, scene.takePendingScroll(pending, sheet.id)?.reportOffset, "the reveal supersedes scrollTop")
    check(pending.isEmpty())
    sheet.scrollY = 0f
    run(root = 5, smooth = 1)
    requireHybridEquals(Triple(5, 1000f, true), moves.last(), "the active sheet glides to its row")
    val end = checkNotNull(landing)
    row.y = 900.5f
    requireHybridEquals(0f to 900.5f, end(), "the sheet's landing follows the measured row")
    sheet.scrollY = 0f
    run(root = 7)
    run(root = 7, smooth = 1)
    requireHybridEquals(2, moves.size, "a reveal from another canvas leaves the sheet alone")
}

private fun testListRevealScrollWrites() {
    val scene = SceneState()
    fun publish(
        revision: Long, geometry: Int, left: Float? = null, top: Float? = null,
        whole: Boolean = revision == 1L, generation: Int = 1,
    ): SceneNode {
        val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
        buf.putLong(revision).putInt(1).put(if (whole) 1.toByte() else 0.toByte())
        buf.putInt(1).putInt(1).putInt(0).putInt(0).putInt(1)
        buf.putInt(1).put((MASK_GEOM or MASK_SCROLL).toByte())
        buf.putInt(generation).put(KIND_SCROLL.toByte()).put(ROLE_NONE.toByte())
        buf.putInt(FLAG_SCROLLS).putInt(0)
        buf.putFloat(0f).putFloat(0f).putFloat(240f).putFloat(120f).put(geometry.toByte())
        if (left != null) buf.putFloat(left)
        if (top != null) buf.putFloat(top)
        buf.putFloat(720f).putFloat(600f).putFloat(Float.POSITIVE_INFINITY).putFloat(Float.NEGATIVE_INFINITY)
        repeat(4) { buf.putInt(0) }
        scene.applyDelta(buf.array().copyOf(buf.position()))
        return checkNotNull(scene.nodes[1])
    }
    fun takeWrite(root: Int = 0): Float? {
        val pending = scene.queueScrollWrites(null, root) ?: return null
        return scene.takePendingScroll(pending, root)?.reportOffset
    }
    val viewport = publish(1, 8, top = 160f)
    requireHybridEquals(160f, takeWrite(), "initial top write")
    viewport.moveScroll(40f, 80f)
    val both = publish(2, 12, left = 999f, top = 160f)
    check(both.scrollX == 480f && both.scrollY == 80f)
    check(takeWrite() == null) { "a left write reported the untouched top" }
    val interrupted = mutableListOf<Boolean>()
    scene.interruptScroll(1, across = false, glide = false) { error("vertical swipe interrupted") }
    scene.interruptScroll(1, across = false, glide = true) { interrupted.add(it) }
    check(interrupted == listOf(true)) { "the glide lost the vertical report" }
    // A command-only loan can share the previous scene's revision.
    val next = ByteBuffer.allocate(96).order(ByteOrder.LITTLE_ENDIAN)
    next.putLong(2).putInt(1).put(0.toByte()).putInt(1).putInt(1)
    repeat(7) { next.putInt(0) }
    next.putInt(0x45585256).putInt(1)
    for (word in intArrayOf(1, 1, 0, 0, 1, 0)) next.putInt(word)
    checkNotNull(scene.applyDelta(next.array().copyOf(next.position())))
    check(!scene.wroteScroll(1, true)) { "the reveal repeated the earlier horizontal write" }
    check(publish(3, 0).scrollY == 80f)
    check(publish(4, 8, top = 160f).scrollY == 160f)
    scene.interruptScroll(1, across = false, glide = true) { interrupted.add(it) }
    check(interrupted == listOf(true, false)) { "the glide reported over the new top" }
    check(publish(5, 8, top = 0f).scrollY == 0f)
    requireHybridEquals(0f, takeWrite(), "reset must move the realized window back to the start")
    check(publish(6, 8, top = 999f).scrollY == 480f)
    requireHybridEquals(480f, takeWrite(), "report the clamped offset")
    check(takeWrite() == null) { "a second sync repeated the write" }
    check(publish(6, 8, top = 1000f).scrollY == 480f)
    check(takeWrite() == null) { "a clamped write did not move the idle viewport" }
    scene.interruptScroll(1, across = false, glide = true) { check(!it) }
    requireHybridEquals(480f, takeWrite(), "a glide can stop exactly at the new top")
    check(scene.replaceDeferredScroll(1, 1, false))
    requireHybridEquals(480f, takeWrite(), "the deferred owner still owes the clamped offset")
    check(scene.replaceDeferredScroll(1, 0, false))
    check(takeWrite() == null) { "a retired generation queued a report" }
    val horizontal = publish(7, 6, left = 12.5f, generation = 2)
    check(horizontal.scrollY == 480f && horizontal.reportOffset == 12.5f)
    requireHybridEquals(12.5f, takeWrite(), "horizontal write")
    horizontal.moveScroll(100f, 50f)
    check(publish(8, 6, left = 12.5f, generation = 2).scrollX == 100f)
    check(!scene.wroteScroll(1, true))
    check(takeWrite() == null) { "a repeated write reported a swipe" }
    val sheet = publish(9, 8, top = 96f)
    sheet.flags = sheet.flags or FLAG_DIALOG_ROOT
    check(takeWrite() == null) { "the page consumed the sheet's report" }
    requireHybridEquals(96f, takeWrite(sheet.id), "the opening sheet reports its top")
    for (top in listOf(999f, 1000f)) {
        val closed = publish(10, 8, top = top)
        closed.flags = closed.flags or FLAG_DIALOG_ROOT
        check(takeWrite() == null)
    }
    requireHybridEquals(480f, takeWrite(sheet.id), "the opening sheet owes its clamped offset")
    check(takeWrite(sheet.id) == null)
    publish(11, 8, top = 120f)
    publish(12, 10, top = 120f)
    check(takeWrite() == null) { "a pending top must not report the untouched left" }
}
