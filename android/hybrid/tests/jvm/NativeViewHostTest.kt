package exact.android

import android.view.Choreographer
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.util.ArrayDeque
import kotlin.math.abs

private fun requireTrue(cond: Boolean, msg: () -> String) {
    if (!cond) throw AssertionError(msg())
}

private fun requireEquals(expected: Any?, actual: Any?, label: String) {
    if (expected != actual) throw AssertionError("$label: expected <$expected>, got <$actual>")
}

private fun requireClose(expected: Float, actual: Float, tol: Float, label: String) {
    if (abs(expected - actual) > tol) {
        throw AssertionError("$label: expected $expected +/- $tol, got $actual")
    }
}

private fun addNode(
    scene: SceneState,
    id: Int,
    parentId: Int = 0,
    kind: Int = KIND_BOX,
    x: Float = 0f,
    y: Float = 0f,
    w: Float = 100f,
    h: Float = 100f,
    opacity: Float = 1f,
    flags: Int = 0,
    inert: Boolean = false,
    children: IntArray = SceneNode.EMPTY_INTS,
): SceneNode {
    val n = SceneNode(id)
    n.parentId = parentId
    n.kind = kind
    n.x = x
    n.y = y
    n.width = w
    n.height = h
    n.opacity = opacity
    n.flags = flags
    n.inert = inert
    n.children = children
    scene.nodes[id] = n
    return n
}

private fun encodeExnv(
    wholeByte: Byte,
    removals: IntArray,
    upserts: List<Triple<Int, ByteArray, ByteArray>>,
): ByteBuffer {
    val buf = ByteBuffer.allocate(4096).order(ByteOrder.LITTLE_ENDIAN)
    buf.putInt(NATIVE_VIEW_TAIL_MAGIC)
    buf.put(wholeByte)
    buf.putInt(removals.size)
    for (r in removals) buf.putInt(r)
    buf.putInt(upserts.size)
    for ((id, tb, pb) in upserts) {
        buf.putInt(id)
        buf.putInt(tb.size)
        buf.put(tb)
        buf.putInt(pb.size)
        buf.put(pb)
    }
    buf.flip()
    return buf
}

private fun encodeExnvStrings(
    whole: Boolean,
    removals: IntArray,
    upserts: List<Triple<Int, String, String>>,
): ByteBuffer = encodeExnv(
    wholeByte = if (whole) 1 else 0,
    removals = removals,
    upserts = upserts.map { (id, tag, props) ->
        Triple(id, tag.toByteArray(StandardCharsets.UTF_8), props.toByteArray(StandardCharsets.UTF_8))
    },
)

/**
 * Deterministic JVM regression suite for Android app-owned native views (`LLP 1024`):
 * 1. `EXNV` tail parsing (whole, incremental upserts + removals, magic rewind, canonical `whole`, strict UTF-8).
 * 2. Strict RFC 8259 flat JSON prop decoding (escapes, surrogate pairs, malformed number/escape/composite rejection).
 * 3. `ExactNativeEvents` wire ordinals derived from `exact_scene::NativeEvent` (passed via args).
 * 4. Session-scoped `ExactModuleContext` (`P12`: two sessions, queued fake scheduler preventing
 *    re-entrant `frames()` double-scheduling and preserving `dt`, worker-thread marshalling, pause/resume/close).
 * 5. Geometry projection (`inert`/`disabled`/`axHidden` propagation, `FLAG_COVERED`, off-center
 *    ancestor transforms, sheet `rootOverride` transforms & clips, `belongsToRootSubtree`).
 * 6. Depth-128 clipping, O(1)-pruned paint order, > 1,200 sibling growable traversal stack,
 *    `CanvasAccessibility.isExposableNode`, and privacy-safe error logs.
 */
object NativeViewHostTest {
    @JvmStatic
    fun main(args: Array<String>) {
        require(args.size == 10) { "Expected ten NativeEvent ordinals from Rust" }
        val expectedOrdinals = args.map { it.toInt() }
        testExnvTailParsingAndFailureGuards()
        testDecodeNativeViewPropsRfc8259()
        testNativeEventsWireOrdinals(expectedOrdinals)
        testModuleContextLifecycleReentrantSchedulingAndIsolation()
        testGeometryInertDisabledHiddenTransformsAndSheetOverride()
        testDeepNestingGrowablePaintOrderAccessibilityAndPrivacyLogs()
        testTicketCaptureOnFailurePartialOverlayHitTestAndLayoutSeq()
        NativeViewOcclusionAndLifecycleTest.runAll()
        NativeViewHostLifecycleTest.runAll()
        NativeViewHardeningTest.runAll()
        println("NativeViewHostTest: all 10 suites passed")
    }

    private fun testExnvTailParsingAndFailureGuards() {
        val wholeBuf = encodeExnvStrings(
            whole = true,
            removals = IntArray(0),
            upserts = listOf(Triple(42, "map-box", """{"city":"sf","level":"12"}""")),
        )
        val parsed = parseNativeViewTail(wholeBuf)!!
        requireTrue(parsed.whole) { "whole flag must be true" }
        requireEquals(0, parsed.removals.size, "no removals")
        requireEquals(1, parsed.upserts.size, "one upsert")
        requireEquals(NativeViewSpec("map-box", """{"city":"sf","level":"12"}"""), parsed.upserts[42], "upsert 42")
        requireEquals(0, wholeBuf.remaining(), "buffer consumed")

        val incBuf = encodeExnvStrings(
            whole = false,
            removals = intArrayOf(7, 9),
            upserts = listOf(Triple(42, "map-box", """{"city":"nyc"}""")),
        )
        val parsedInc = parseNativeViewTail(incBuf)!!
        requireTrue(!parsedInc.whole) { "incremental whole must be false" }
        requireEquals(listOf(7, 9), parsedInc.removals.toList(), "removals")
        requireEquals("nyc", decodeNativeViewPropsStrict(parsedInc.upserts[42]!!.propsJson)!!["city"], "updated city")

        // Non-matching magic leaves buffer position unchanged.
        val other = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN)
        other.putInt(0x12345678)
        other.putInt(99)
        other.flip()
        requireEquals(null, parseNativeViewTail(other), "non-matching magic returns null")
        requireEquals(0, other.position(), "position restored on magic mismatch")

        fun requireThrowsIllegalState(label: String, block: () -> Unit) {
            var threw = false
            try {
                block()
            } catch (_: IllegalStateException) {
                threw = true
            }
            requireTrue(threw) { "$label must throw IllegalStateException" }
        }

        // Truncated header refused.
        val trunc = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN)
        trunc.putInt(NATIVE_VIEW_TAIL_MAGIC)
        trunc.putInt(0)
        trunc.flip()
        requireThrowsIllegalState("truncated EXNV header") { parseNativeViewTail(trunc) }

        // Non-canonical whole byte (2) refused.
        val badWhole = encodeExnv(2, IntArray(0), emptyList())
        requireThrowsIllegalState("non-canonical EXNV whole flag") { parseNativeViewTail(badWhole) }

        // Malformed UTF-8 in tag refused instead of U+FFFD replacement.
        val badTagUtf8 = encodeExnv(0, IntArray(0), listOf(Triple(1, byteArrayOf(0xFF.toByte(), 0xFE.toByte()), "{}".toByteArray())))
        requireThrowsIllegalState("invalid UTF-8 tag") { parseNativeViewTail(badTagUtf8) }

        // Malformed UTF-8 in props refused.
        val badPropsUtf8 = encodeExnv(0, IntArray(0), listOf(Triple(1, "map-box".toByteArray(), byteArrayOf(0xC0.toByte(), 0xAF.toByte()))))
        requireThrowsIllegalState("invalid UTF-8 props") { parseNativeViewTail(badPropsUtf8) }

        // Duplicate nodeId in same EXNV tail refused (P13).
        val dupNode = encodeExnvStrings(
            whole = false,
            removals = IntArray(0),
            upserts = listOf(Triple(42, "map-box", "{}"), Triple(42, "map-box", "{}")),
        )
        requireThrowsIllegalState("duplicate EXNV nodeId") { parseNativeViewTail(dupNode) }

        // Duplicate removal IDs and removal+upsert overlap refused (P13).
        val dupRem = encodeExnvStrings(whole = false, removals = intArrayOf(7, 7), upserts = emptyList())
        requireThrowsIllegalState("duplicate EXNV removal") { parseNativeViewTail(dupRem) }
        val overlap = encodeExnvStrings(
            whole = false,
            removals = intArrayOf(7),
            upserts = listOf(Triple(7, "map-box", "{}")),
        )
        requireThrowsIllegalState("EXNV removal+upsert overlap") { parseNativeViewTail(overlap) }
    }

    private fun testDecodeNativeViewPropsRfc8259() {
        requireEquals(null, decodeNativeViewPropsStrict(""), "empty string rejected")
        requireEquals(emptyMap<String, String>(), decodeNativeViewPropsStrict("{}"), "empty object valid")

        val json = """{
            "title": "Caf\u00E9 \"Exact\"\nLine\\2",
            "emoji": "\uD83D\uDE00",
            "count": 42,
            "zero": 0,
            "ratio": -3.5e+1,
            "active": true,
            "hidden": false,
            "empty": null,
            "nested": {"a": [1, {"b": "}"}]},
            "arr": [1, "x", [2, true, null]]
        }"""
        val props = decodeNativeViewPropsStrict(json)!!
        requireEquals("Caf\u00E9 \"Exact\"\nLine\\2", props["title"], "escaped string")
        requireEquals("\uD83D\uDE00", props["emoji"], "valid surrogate pair")
        requireEquals("42", props["count"], "integer")
        requireEquals("0", props["zero"], "zero")
        requireEquals("-3.5e+1", props["ratio"], "float scientific")
        requireEquals("true", props["active"], "bool true")
        requireEquals("false", props["hidden"], "bool false")
        requireEquals(null, props["empty"], "null omitted")
        requireEquals(null, props["nested"], "nested object skipped")
        requireEquals(null, props["arr"], "nested array skipped")
        requireEquals(7, props.size, "only flat scalar entries retained")

        // Last-key-wins parity with Apple/Web when duplicate keys end with null or composite values.
        val dupNull = decodeNativeViewPropsStrict("""{"a": "old", "a": null, "b": "x", "b": {"k": 1}, "c": "y", "c": [1]}""")!!
        requireEquals(emptyMap<String, String>(), dupNull, "null/composite duplicate keys remove prior scalar")

        // Malformed JSON inputs must fail closed (null from strict decoder).
        val invalidCases = listOf(
            """{"bad": "unterminated""",
            """{"k": 1} trailing""",
            """{} trailing""",
            """{"n": 01}""",
            """{"n": -}""",
            """{"n": 1.}""",
            """{"n": 1e}""",
            """{"n": 1e+}""",
            """{"u": "\u+0041"}""",
            """{"u": "\uD800"}""",
            """{"u": "\uDC00"}""",
            """{"u": "\uD800\u0041"}""",
            "{\"ctrl\": \"a\u0007b\"}",
            """{"a": 1,}""",
            """{"a": 1,""",
            """{"nested": {"bad": 01}}""",
            """{"arr": [1,]}""",
            """{"arr": [1, 2}""",
        )
        for (bad in invalidCases) {
            requireEquals(null, decodeNativeViewPropsStrict(bad), "malformed JSON must be rejected: $bad")
        }
    }

    private fun testNativeEventsWireOrdinals(expectedOrdinals: List<Int>) {
        val log = ArrayList<Pair<Int, String>>()
        var lastSize = 0f to 0f
        val events = ExactNativeEvents(
            emit = { kind, value -> log.add(kind to value) },
            onIntrinsicSize = { w, h -> lastSize = w to h },
        )
        events.press()
        events.focus()
        events.blur()
        events.key("Enter")
        events.hover(true)
        events.hover(false)
        events.change("v2")
        events.load()
        events.message("hello")
        events.submit()
        events.intrinsicSize(120f, 48f)

        val expectedPayloads = listOf("", "", "", "Enter", "", "", "v2", "", "hello", "")
        val expected = expectedOrdinals.zip(expectedPayloads)
        requireEquals(expected, log, "wire ordinals match exact_scene::NativeEvent")
        requireEquals(120f to 48f, lastSize, "intrinsic size callback")
    }

    private fun testModuleContextLifecycleReentrantSchedulingAndIsolation() {
        // Queued fake scheduler detects duplicate Choreographer.postFrameCallback calls.
        class QueuedFakeScheduler {
            val timers = LinkedHashMap<Runnable, Long>()
            val frameQueue = ArrayDeque<Choreographer.FrameCallback>()
            val mainQueue = ArrayDeque<() -> Unit>()
            var deferMain = false

            fun makeContext(): ExactModuleContext = ExactModuleContext(
                postDelayedHook = { ms, r -> timers[r] = ms },
                removeCallbacksHook = { r -> timers.remove(r) },
                scheduleFrameHook = { cb -> frameQueue.addLast(cb) },
                cancelFrameHook = { cb -> frameQueue.remove(cb) },
                postMainHook = { block ->
                    if (deferMain) mainQueue.addLast(block) else block()
                },
            )

            fun drainMain() {
                while (mainQueue.isNotEmpty()) mainQueue.removeFirst().invoke()
            }

            fun stepFrame(nanos: Long) {
                val n = frameQueue.size
                for (i in 0 until n) {
                    frameQueue.removeFirst().doFrame(nanos)
                }
            }
        }

        val schedA = QueuedFakeScheduler()
        val schedB = QueuedFakeScheduler()
        val ctxA = schedA.makeContext()
        val ctxB = schedB.makeContext()

        val ticksA = ArrayList<ExactFrameTick>()
        val chainedTicks = ArrayList<ExactFrameTick>()
        val ticksB = ArrayList<ExactFrameTick>()
        lateinit var t2: ExactTicket
        var tChained: ExactTicket? = null
        var t2Hits = 0
        val t1 = ctxA.frames { tick ->
            ticksA.add(tick)
            // Re-entrant frames() registration during doFrame must NOT double-schedule or zero dt.
            if (ticksA.size == 1) {
                tChained = ctxA.frames { chainedTicks.add(it) }
            }
            if (ticksA.size == 2) t2.stop()
        }
        t2 = ctxA.frames { t2Hits++ }
        val tb = ctxB.frames { ticksB.add(it) }

        requireEquals(1, schedA.frameQueue.size, "initial queue has exactly 1 frame callback")
        schedA.stepFrame(10_000_000L) // 10 ms, dt = 0; registers chained callback re-entrantly
        requireEquals(1, schedA.frameQueue.size, "re-entrant frames() must NOT double-schedule")
        schedA.stepFrame(26_000_000L) // 26 ms, dt = 16 -> preserves dt and stops t2 mid-frame
        requireEquals(1, schedA.frameQueue.size, "still exactly 1 frame callback queued")
        requireEquals(2, ticksA.size, "session A received 2 ticks")
        requireClose(0f, ticksA[0].dt.toFloat(), 0.001f, "first dt")
        requireClose(16f, ticksA[1].dt.toFloat(), 0.001f, "second dt preserved after re-entrant frames()")
        requireEquals(1, chainedTicks.size, "chained callback ran on second frame")
        requireClose(16f, chainedTicks[0].dt.toFloat(), 0.001f, "chained callback got dt=16")
        requireEquals(1, t2Hits, "t2 stopped mid-frame before second callback")

        // Worker-thread frames()/stop() marshalling: stop() before main runs suppresses registration.
        schedA.deferMain = true
        var workerHits = 0
        val workerTicket = ctxA.frames { workerHits++ }
        workerTicket.stop()
        schedA.drainMain()
        schedA.deferMain = false
        schedA.stepFrame(42_000_000L)
        requireEquals(0, workerHits, "worker-cancelled ticket never fires")

        // Worker-thread stop() on an already-installed frame callback suppresses delivery even
        // before the queued main-thread removal executes.
        var racedHits = 0
        val racedTicket = ctxA.frames { racedHits++ }
        schedA.deferMain = true
        racedTicket.stop() // removal is queued on mainQueue, NOT drained yet
        schedA.stepFrame(58_000_000L)
        requireEquals(0, racedHits, "atomic stopped guard blocks delivery before queued removal runs")
        schedA.drainMain()
        schedA.deferMain = false

        // SharedNativeModuleState pre-ack event buffering: discard drops uncommitted events; flush delivers them.
        val deliveredEvents = ArrayList<String>()
        val shared = SharedNativeModuleState(
            moduleFactory = { ctx -> object : ExactModule(ctx) {} },
            moduleContext = schedA.makeContext(),
        )
        shared.deferringEvents = true
        shared.enqueueEvent { deliveredEvents.add("dropped-on-refuse") }
        requireEquals(0, deliveredEvents.size, "buffered event must not deliver before settlement")
        shared.discardPendingEvents()
        requireEquals(0, deliveredEvents.size, "discarded event never delivers")

        shared.deferringEvents = true
        shared.enqueueEvent { deliveredEvents.add("committed-load") }
        requireEquals(0, deliveredEvents.size, "still buffered until flush")
        shared.flushPendingEvents()
        requireEquals(listOf("committed-load"), deliveredEvents, "flushed event delivers after settlement")

        // Worker-thread enqueue while deferringEvents==true must marshal to mainQueue without
        // mutating pendingEvents on the caller thread, then deliver safely on main.
        shared.deferringEvents = true
        schedA.deferMain = true
        shared.enqueueEvent { deliveredEvents.add("worker-deferred") }
        requireEquals(0, shared.pendingEvents.size, "worker call must not mutate pendingEvents off-main")
        requireEquals(1, schedA.mainQueue.size, "worker call marshaled onto mainQueue")
        shared.flushPendingEvents()
        schedA.drainMain()
        schedA.deferMain = false
        requireEquals(
            listOf("committed-load", "worker-deferred"),
            deliveredEvents,
            "worker event delivers cleanly once main queue drains after flush",
        )
        shared.close()

        // Throwing `views` getter destroys the candidate and leaves SharedNativeModuleState clean for retry.
        var viewsAttempt = 0
        var destroyedCandidates = 0
        val retryShared = SharedNativeModuleState(
            moduleFactory = { ctx ->
                object : ExactModule(ctx) {
                    override val views: Map<String, ExactNativeFactory>
                        get() {
                            viewsAttempt++
                            if (viewsAttempt == 1) throw IllegalStateException("transient views getter failure")
                            return emptyMap()
                        }
                    override fun destroy() {
                        destroyedCandidates++
                    }
                }
            },
            moduleContext = schedA.makeContext(),
        )
        var getterThrew = false
        try {
            retryShared.ensureModule()
        } catch (_: IllegalStateException) {
            getterThrew = true
        }
        requireTrue(getterThrew) { "first ensureModule() must propagate throwing views getter" }
        requireEquals(1, destroyedCandidates, "failed candidate module must be destroyed")
        requireEquals(null, retryShared.module, "failed module must not stay cached")
        retryShared.ensureModule()
        requireTrue(retryShared.module != null && retryShared.factories != null) { "retry succeeds cleanly" }
        retryShared.close()

        // Pause cancels frame callback; resume re-schedules with reset dt=0.
        ctxA.onPause()
        requireEquals(0, schedA.frameQueue.size, "pause cancels scheduled frame")
        ctxA.onResume()
        requireEquals(1, schedA.frameQueue.size, "resume re-schedules active frame loop")
        schedA.stepFrame(100_000_000L)
        requireClose(0f, ticksA.last().dt.toFloat(), 0.001f, "post-resume dt resets to 0")

        // Timer scheduling and cancellation before firing.
        var fired = 0
        var cancelledFired = 0
        val okTimer = ctxA.after(50.0) { fired++ }
        val dropTimer = ctxA.after(25.0) { cancelledFired++ }
        val droppedRunnable = schedA.timers.keys.last()
        dropTimer.stop()
        requireEquals(1, schedA.timers.size, "cancelled timer removed from scheduler")
        droppedRunnable.run()
        requireEquals(0, cancelledFired, "cancelled timer never fires")
        val okRunnable = schedA.timers.keys.first()
        schedA.timers.remove(okRunnable)
        okRunnable.run()
        requireEquals(1, fired, "active timer fires once")
        okTimer.stop()

        // Closing session A clears its timers/frames without touching session B (P12).
        var afterCloseFired = 0
        ctxA.after(10.0) { afterCloseFired++ }
        ctxA.close()
        requireEquals(0, schedA.timers.size, "close cancels pending timers")
        requireEquals(0, schedA.frameQueue.size, "close cancels frame loop")
        ctxA.after(10.0) { afterCloseFired++ }
        requireEquals(0, schedA.timers.size, "post-close after is no-op")
        requireEquals(0, afterCloseFired, "post-close callback never fires")

        requireEquals(1, schedB.frameQueue.size, "session B frame loop still active after session A close")
        schedB.stepFrame(50_000_000L)
        requireEquals(1, ticksB.size, "session B still ticks")
        t1.stop()
        tChained?.stop()
        tb.stop()
        ctxB.close()
    }

    private fun testGeometryInertDisabledHiddenTransformsAndSheetOverride() {
        val scene = SceneState()
        addNode(scene, 1, w = 400f, h = 400f, children = intArrayOf(2, 4, 6))
        addNode(
            scene,
            2,
            parentId = 1,
            w = 200f,
            h = 100f,
            inert = true,
            flags = FLAG_DISABLED or FLAG_AX_HIDDEN,
            children = intArrayOf(3),
        )
        val nvInert = addNode(scene, 3, parentId = 2, kind = KIND_NATIVE_VIEW, x = 10f, y = 12f, w = 120f, h = 60f, inert = true)
        addNode(scene, 4, parentId = 1, w = 200f, h = 100f, inert = true, flags = FLAG_COVERED, children = intArrayOf(5))
        val nvCovered = addNode(scene, 5, parentId = 4, kind = KIND_NATIVE_VIEW, x = 10f, y = 12f, w = 120f, h = 60f, flags = FLAG_COVERED)
        // Dialog sheet root beneath an inert ancestor (active modal escapes inert per Snapshot::inert).
        addNode(scene, 8, parentId = 1, w = 400f, h = 400f, inert = true, children = intArrayOf(6))
        val sheet = addNode(scene, 6, parentId = 8, x = 50f, y = 80f, w = 300f, h = 200f, flags = FLAG_DIALOG_ROOT, children = intArrayOf(7))
        sheet.clipEnabled = true
        sheet.clipX = 0f
        sheet.clipY = 0f
        sheet.clipW = 100f
        sheet.clipH = 200f
        val nvSheet = addNode(scene, 7, parentId = 6, kind = KIND_NATIVE_VIEW, x = 20f, y = 30f, w = 120f, h = 60f, inert = false)
        scene.roots = intArrayOf(1)
        scene.nodes[1]!!.children = intArrayOf(2, 4, 8)

        val projInert = ExactNativeViewHost.projectNativeViewGeometry(scene, nvInert)!!
        requireTrue(projInert.isInert) { "effective node.inert propagates" }
        requireTrue(!projInert.isDisabled) { "ancestor disabled does not propagate (matches CoreEngine target-level disabled)" }
        requireTrue(projInert.isAxHidden) { "ancestor axHidden propagates" }
        requireClose(10f, projInert.leftDp, 0.01f, "inert leftDp")
        requireClose(12f, projInert.topDp, 0.01f, "inert topDp")
        nvInert.flags = FLAG_DISABLED
        requireTrue(ExactNativeViewHost.projectNativeViewGeometry(scene, nvInert)!!.isDisabled) {
            "target-level node.isDisabled propagates"
        }
        nvInert.flags = 0

        requireEquals(null, ExactNativeViewHost.projectNativeViewGeometry(scene, nvCovered), "covered route returns null")

        // Main host excludes dialog sheet node; sheet host (rootOverride=6) includes it with root pgt & clip
        // and preserves active-modal non-inert escape despite inertShell above it.
        requireTrue(!ExactNativeViewHost.belongsToRootSubtree(scene, 7, 0)) { "main host excludes dialog descendant" }
        requireTrue(ExactNativeViewHost.belongsToRootSubtree(scene, 7, 6)) { "sheet host owns dialog descendant" }
        requireTrue(!ExactNativeViewHost.belongsToRootSubtree(scene, 3, 6)) { "sheet host excludes main node" }
        requireEquals(null, ExactNativeViewHost.projectNativeViewGeometry(scene, nvSheet, rootOverride = 0), "main projection excludes dialog node")
        val sheetDrag = GestureController.TransformState().apply {
            tx = 15f
            ty = 25f
        }
        val projSheet = ExactNativeViewHost.projectNativeViewGeometry(scene, nvSheet, rootOverride = 6) {
            if (it == 6) sheetDrag else null
        }!!
        requireTrue(!projSheet.isInert) { "active modal sheet child escapes inert ancestor" }
        requireEquals(false to false, ExactNativeViewHost.resolveEffectiveInertAndDisabled(scene, nvSheet, rootOverride = 6), "hidden active modal sheet child stays non-inert")
        requireClose(35f, projSheet.leftDp, 0.01f, "sheet override applies root gesture tx (20 + 15)")
        requireClose(55f, projSheet.topDp, 0.01f, "sheet override applies root gesture ty (30 + 25)")
        requireClose(80f, projSheet.localClipRightDp, 0.01f, "sheet override applies root clipW (100 - 20)")

        // Off-center native view under parent scale=2 and rotate=90 about center (100, 50).
        val tScene = SceneState().apply { trackNativeViews = true }
        addNode(tScene, 1, w = 200f, h = 100f, children = intArrayOf(2)).testId = "scaled-ancestor"
        val nv = addNode(tScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 120f, y = 40f, w = 20f, h = 20f)
        tScene.roots = intArrayOf(1)
        val scale2 = GestureController.TransformState().apply { scale = 2f }
        val pScale = ExactNativeViewHost.projectNativeViewGeometry(tScene, nv) { if (it == 1) scale2 else null }!!
        requireClose(150f, pScale.leftDp, 0.01f, "scaled off-center leftDp")
        requireClose(40f, pScale.topDp, 0.01f, "scaled off-center topDp")
        requireClose(2f, pScale.scale, 0.001f, "scaled off-center scale")
        requireEquals(
            CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL,
            CanvasAccessibility.hitVirtualAt(
                tScene, 160f, 50f, 200f, 100f,
                transformFor = { if (it == 1) scale2 else null },
                includeSentinels = true,
            ),
            "TalkBack Explore-by-Touch hits scaled native view center (160,50) instead of exposable ancestor",
        )

        val rot90 = GestureController.TransformState().apply { rotateDeg = 90f }
        val pRot = ExactNativeViewHost.projectNativeViewGeometry(tScene, nv) { if (it == 1) rot90 else null }!!
        requireClose(90f, pRot.leftDp, 0.01f, "rotated 90 leftDp")
        requireClose(70f, pRot.topDp, 0.01f, "rotated 90 topDp")
        requireClose(90f, pRot.rotationDeg, 0.01f, "rotated 90 deg")
        requireEquals(
            CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL,
            CanvasAccessibility.hitVirtualAt(
                tScene, 100f, 80f, 200f, 100f,
                transformFor = { if (it == 1) rot90 else null },
                includeSentinels = true,
            ),
            "TalkBack Explore-by-Touch hits rotated native view center (100,80) instead of exposable ancestor",
        )

        // 45-degree rotated view crossing a scroll viewport edge carries an exact convex clip quad:
        // points inside the unclipped half pass pointInClipQuad; points across the scroll edge fail.
        val rScene = SceneState()
        val scroller = addNode(rScene, 1, w = 200f, h = 100f, flags = FLAG_SCROLLS, children = intArrayOf(2))
        scroller.scrollY = 0f
        val rNv = addNode(rScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 50f, y = 40f, w = 100f, h = 100f)
        rScene.roots = intArrayOf(1)
        val rot45 = GestureController.TransformState().apply { rotateDeg = 45f }
        val pRot45 = ExactNativeViewHost.projectNativeViewGeometry(rScene, rNv) { if (it == 2) rot45 else null }!!
        val quad = pRot45.localClipQuadDp
        requireTrue(quad != null && quad.size >= 6 && quad.size % 2 == 0) { "rotated clipped view must emit convex local clip polygon" }
        requireTrue(pointInClipQuad(50f, 50f, quad!!)) { "visible center (50,50) must be inside rotated clip polygon" }
        // Local corner (100,100) rotates around (50,50) to host y = 90 + 50*sqrt(2) ≈ 160.7 > viewport bottom 100.
        requireTrue(!pointInClipQuad(100f, 100f, quad)) { "clipped rotated corner (100,100) must lie outside clip polygon" }
        // Local top-left (0,0) rotates around (50,50) to host y = 90 - 50*sqrt(2) ≈ 19.3 inside [0,100].
        requireTrue(pointInClipQuad(0f, 0f, quad)) { "unclipped rotated corner (0,0) must lie inside clip polygon" }

        // +45° rotated scroller with overflowing -45° counter-rotated child (net leaf rotation 0°):
        // rotated ancestor clip edges MUST clip corners outside the scroller's rotated diamond.
        val ancRotScene = SceneState()
        addNode(ancRotScene, 1, x = 50f, y = 50f, w = 100f, h = 100f, flags = FLAG_SCROLLS, children = intArrayOf(2))
        val counterChild = addNode(ancRotScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = -20f, y = -20f, w = 140f, h = 140f)
        ancRotScene.roots = intArrayOf(1)
        val rotPlus45 = GestureController.TransformState().apply { rotateDeg = 45f }
        val rotMinus45 = GestureController.TransformState().apply { rotateDeg = -45f }
        val pAncRot = ExactNativeViewHost.projectNativeViewGeometry(ancRotScene, counterChild) { id ->
            when (id) {
                1 -> rotPlus45
                2 -> rotMinus45
                else -> null
            }
        }!!
        val ancPoly = pAncRot.localClipQuadDp
        requireTrue(ancPoly != null && ancPoly.size >= 6) { "rotated ancestor clip must emit exact local clip polygon" }
        requireTrue(pointInClipQuad(70f, 70f, ancPoly!!)) { "child center (70,70) must be inside rotated scroller diamond" }
        // Child local corner (0,0) sits at host (30,30) which is outside the +45° rotated 100x100 diamond centered at (100,100).
        requireTrue(!pointInClipQuad(0f, 0f, ancPoly)) { "child corner (0,0) outside rotated scroller diamond must be clipped" }
        requireTrue(!pointInClipQuad(140f, 140f, ancPoly)) { "child corner (140,140) outside rotated scroller diamond must be clipped" }

        // Split-column ancestor clips to [0, colW] x [0, max(pH, viewHeightDp)] matching ExactCanvasView.
        val colScene = SceneState()
        addNode(colScene, 1, x = 0f, y = 40f, w = 200f, h = 100f, children = intArrayOf(2))
        colScene.entryByNode[1] = SceneEntry(
            visit = 1L, nodeId = 1, outlet = 1, colX = 10f, colW = 150f, order = 0, modalGroup = 0,
            column = 0, presentation = 0, selected = true, backGuarded = false, isPlaceholder = false,
        )
        val colNv = addNode(colScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = -20f, w = 100f, h = 60f)
        colScene.roots = intArrayOf(1)
        val pCol = ExactNativeViewHost.projectNativeViewGeometry(colScene, colNv, viewHeightDp = 300f)!!
        requireClose(20f, pCol.localClipTopDp, 0.01f, "axis-aligned column clips negative local Y at 0")
        requireClose(60f, pCol.localClipBottomDp, 0.01f, "column bottom keeps view within max(pH, viewHeightDp)")
        val pColRot = ExactNativeViewHost.projectNativeViewGeometry(colScene, colNv, viewHeightDp = 300f) {
            if (it == 2) rot45 else null
        }!!
        val colQuad = pColRot.localClipQuadDp
        requireTrue(colQuad != null && colQuad.size >= 6) { "rotated column clip emits convex polygon" }
        // Corner (0,0) rotated 45° around (50,30) lands at y = -20 + 30 + (-50*s - 30*c) ≈ -46.6 < column top 0.
        requireTrue(!pointInClipQuad(0f, 0f, colQuad!!)) { "rotated corner above column top (y<0) must be clipped" }
        requireTrue(pointInClipQuad(50f, 55f, colQuad)) { "point inside column bounds remains unclipped" }

        // Lifted reorder row hides descendant native view in both paint-order and geometry projection.
        requireEquals(
            null,
            ExactNativeViewHost.projectNativeViewGeometry(tScene, nv, hiddenReorderRowId = 1),
            "lifted reorder row ancestor excludes native view",
        )
        val liftedOrder = ArrayList<Int>()
        ExactNativeViewHost.collectNativeViewPaintOrder(
            tScene,
            setOf(2),
            ExactNativeViewHost.computeNativeViewAncestors(tScene, setOf(2)),
            liftedOrder,
            hiddenReorderRowId = 1,
        )
        requireEquals(emptyList<Int>(), liftedOrder, "lifted reorder row skipped in paint order")
    }

    private fun testDeepNestingGrowablePaintOrderAccessibilityAndPrivacyLogs() {
        // Depth 128 nesting with root clipping.
        val depth = 128
        val deep = SceneState()
        for (i in 1..depth) {
            val n = addNode(
                deep,
                id = i,
                parentId = if (i == 1) 0 else i - 1,
                x = 1f,
                y = 0f,
                w = 250f,
                h = 150f,
                children = intArrayOf(i + 1),
            )
            if (i == 1) {
                n.clipEnabled = true
                n.clipX = 0f
                n.clipY = 0f
                n.clipW = 200f
                n.clipH = 150f
            }
        }
        val nvId = depth + 1
        val nv = addNode(deep, id = nvId, parentId = depth, kind = KIND_NATIVE_VIEW, x = 0f, y = 10f, w = 120f, h = 60f)
        deep.roots = intArrayOf(1)
        val proj = ExactNativeViewHost.projectNativeViewGeometry(deep, nv)!!
        requireClose(128f, proj.leftDp, 0.01f, "depth-128 leftDp")
        requireClose(73f, proj.localClipRightDp, 0.01f, "depth-128 local clip right (201 - 128)")

        // Growable traversal stack handles > 1,200 native-view siblings without silently dropping any.
        val wide = SceneState()
        val count = 1250
        val kids = IntArray(count) { 10 + it }
        addNode(wide, 1, w = 400f, h = 8000f, children = kids)
        val wideIds = HashSet<Int>(count)
        for (cid in kids) {
            addNode(wide, cid, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 20f)
            wideIds.add(cid)
        }
        wide.roots = intArrayOf(1)
        val wideAnc = ExactNativeViewHost.computeNativeViewAncestors(wide, wideIds)
        val wideOrder = ArrayList<Int>(count)
        ExactNativeViewHost.collectNativeViewPaintOrder(wide, wideIds, wideAnc, wideOrder)
        requireEquals(count, wideOrder.size, "growable stack preserves all 1,250 siblings")
        requireEquals(kids.first(), wideOrder.first(), "first sibling preserved")
        requireEquals(kids.last(), wideOrder.last(), "last sibling preserved")

        // Pruned paint-order walk visits O(1) nodes independent of unrelated sibling size.
        fun countVisits(unrelated: Int): Int {
            val s = SceneState()
            addNode(s, 1, w = 400f, h = 800f, children = intArrayOf(2, 4))
            addNode(s, 2, parentId = 1, w = 200f, h = 120f, children = intArrayOf(3))
            addNode(s, 3, parentId = 2, kind = KIND_NATIVE_VIEW, w = 200f, h = 120f)
            val leaves = IntArray(unrelated) { 100 + it }
            addNode(s, 4, parentId = 1, y = 200f, w = 400f, h = 500f, children = leaves)
            for (i in 0 until unrelated) {
                addNode(s, 100 + i, parentId = 4, kind = KIND_TEXT, y = i.toFloat(), w = 200f, h = 20f)
            }
            s.roots = intArrayOf(1)
            val ids = setOf(3)
            val anc = ExactNativeViewHost.computeNativeViewAncestors(s, ids)
            val order = ArrayList<Int>()
            val visited = ExactNativeViewHost.collectNativeViewPaintOrder(s, ids, anc, order)
            requireEquals(listOf(3), order, "paint order discovers native view")
            return visited
        }
        requireEquals(3, countVisits(50), "O(1) visits at 50 leaves")
        requireEquals(3, countVisits(500), "O(1) visits at 500 leaves")

        // Cached sibling occlusion stays O(N) (zero subtree visits) across flat non-overlapping native siblings.
        fun countOcclusionVisits(siblingCount: Int): Int {
            val s = SceneState()
            val sibs = IntArray(siblingCount) { 10 + it }
            addNode(s, 1, w = 400f, h = 8000f, children = sibs)
            for (i in 0 until siblingCount) {
                addNode(s, 10 + i, parentId = 1, kind = KIND_NATIVE_VIEW, y = i * 40f, w = 100f, h = 30f)
            }
            s.roots = intArrayOf(1)
            val cache = OcclusionSyncCache()
            val counter = IntArray(1)
            for (i in 0 until siblingCount) {
                requireTrue(
                    !s.coveredByLaterSibling(
                        id = 10 + i,
                        l = 0f,
                        t = i * 40f,
                        r = 100f,
                        b = i * 40f + 30f,
                        strictOpaqueUnrounded = true,
                        requirePointerOpaque = true,
                        cache = cache,
                        visitCounter = counter,
                    ),
                ) { "non-overlapping native siblings must not occlude" }
            }
            return counter[0]
        }
        requireEquals(0, countOcclusionVisits(50), "O(1) occlusion visits across 50 native siblings")
        requireEquals(0, countOcclusionVisits(500), "O(1) occlusion visits across 500 native siblings")

        // 256 dp Y-buckets also keep disjoint OPAQUE card containers O(N) instead of O(N^2),
        // and cache keys isolate requirePointerOpaque flag combinations cleanly.
        fun countOpaqueCardOcclusionVisits(siblingCount: Int): Int {
            val s = SceneState()
            val sibs = IntArray(siblingCount) { 10 + it }
            addNode(s, 1, w = 400f, h = siblingCount * 40f, children = sibs)
            for (i in 0 until siblingCount) {
                val cid = 10 + i
                val lid = 10000 + i
                val card = addNode(s, cid, parentId = 1, kind = KIND_BOX, y = i * 40f, w = 100f, h = 30f, children = intArrayOf(lid))
                card.bgColor = 0xFFFFFFFF.toInt()
                addNode(s, lid, parentId = cid, kind = KIND_TEXT, y = 4f, w = 80f, h = 20f)
            }
            s.roots = intArrayOf(1)
            val cache = OcclusionSyncCache()
            val counter = IntArray(1)
            for (i in 0 until siblingCount) {
                requireTrue(
                    !s.coveredByLaterSibling(
                        id = 10 + i,
                        l = 0f,
                        t = i * 40f,
                        r = 100f,
                        b = i * 40f + 30f,
                        strictOpaqueUnrounded = true,
                        requirePointerOpaque = true,
                        cache = cache,
                        visitCounter = counter,
                    ),
                ) { "disjoint opaque cards must not occlude" }
            }
            return counter[0]
        }
        val opaque50 = countOpaqueCardOcclusionVisits(50)
        val opaque500 = countOpaqueCardOcclusionVisits(500)
        requireTrue(opaque500 <= 500 * 14 && opaque500 < opaque50 * 15) {
            "Y-buckets keep 500 opaque card siblings linear (got 50=$opaque50, 500=$opaque500)"
        }
        val flagScene = SceneState()
        addNode(flagScene, 1, w = 200f, h = 200f, children = intArrayOf(2, 3))
        addNode(flagScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        addNode(flagScene, 3, parentId = 1, kind = KIND_BOX, w = 100f, h = 100f).apply {
            bgColor = 0xFF000000.toInt()
            textFlags = 32 // pointer-events: none
        }
        flagScene.roots = intArrayOf(1)
        val flagCache = OcclusionSyncCache()
        requireTrue(
            !flagScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true, cache = flagCache),
        ) { "requirePointerOpaque=true skips pointer-events: none cover" }
        requireTrue(
            flagScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = false, cache = flagCache),
        ) { "same OcclusionSyncCache with requirePointerOpaque=false must not reuse pointer-opaque index" }
        flagScene.nodes[3]!!.apply {
            textFlags = 0
            inert = true
        }
        flagCache.clear()
        requireTrue(
            !flagScene.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, requirePointerOpaque = true, cache = flagCache),
        ) { "opaque inert sibling does not hide interactive native view under requirePointerOpaque=true" }

        // Ancestor Contract backdrop compositing restores painted parent backgrounds behind punch-holes
        // (including reduced-opacity opaque native views and ancestor gesture opacity) while returning 0
        // when no colored ancestor exists (preserving world surfaces).
        val bgScene = SceneState()
        addNode(bgScene, 1, w = 300f, h = 300f, children = intArrayOf(2)).apply { bgColor = 0xFF102030.toInt() }
        addNode(bgScene, 2, parentId = 1, w = 200f, h = 200f, children = intArrayOf(3)).apply { bgColor = 0x80FFFFFF.toInt() }
        val bgNv = addNode(bgScene, 3, parentId = 2, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        bgScene.roots = intArrayOf(1)
        val comp = resolveNativeBackdropColor(bgScene, 3)
        requireEquals(0xFF, comp ushr 24, "composited backdrop over opaque ancestor is opaque")
        requireTrue(((comp ushr 16) and 0xFF) in 0x85..0x8A) { "red channel srcOver blended" }
        bgNv.bgColor = 0xFF00FF00.toInt()
        requireEquals(0, resolveNativeBackdropColor(bgScene, 3, effectiveAlpha = 1f), "fully opaque native view needs no backdrop")
        requireEquals(comp, resolveNativeBackdropColor(bgScene, 3, effectiveAlpha = 0.5f), "reduced-opacity opaque native view keeps ancestor backdrop")
        val fadeAnc = GestureController.TransformState().apply { opacity = 0f }
        requireEquals(0, resolveNativeBackdropColor(bgScene, 3, effectiveAlpha = 0.5f) { if (it == 1) fadeAnc else null }, "zero ancestor gesture opacity zeroes backdrop")
        val clearBgScene = SceneState()
        addNode(clearBgScene, 1, w = 300f, h = 300f, children = intArrayOf(2))
        addNode(clearBgScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        clearBgScene.roots = intArrayOf(1)
        requireEquals(0, resolveNativeBackdropColor(clearBgScene, 2), "no colored ancestor yields 0 backdrop")

        // TalkBack DFS reading-order neighbors link negative-Z native views between adjacent virtual nodes.
        val orderScene = SceneState()
        addNode(orderScene, 1, w = 300f, h = 300f, children = intArrayOf(2, 3, 4))
        addNode(orderScene, 2, parentId = 1, kind = KIND_TEXT, y = 0f, w = 100f, h = 20f).apply { text = "Before" }
        addNode(orderScene, 3, parentId = 1, kind = KIND_NATIVE_VIEW, y = 30f, w = 100f, h = 80f)
        addNode(orderScene, 4, parentId = 1, kind = KIND_TEXT, y = 120f, w = 100f, h = 20f).apply { text = "After" }
        orderScene.roots = intArrayOf(1)
        val neighbors = computeNativeViewTraversalNeighbors(orderScene, setOf(3))
        requireEquals(
            NativeViewProjection.TraversalAnchor(afterVirtualId = 2, beforeVirtualId = 4, afterNativeId = 0),
            neighbors[3],
            "native view links between preceding and following virtual nodes",
        )
        // Non-clipping parent allows Explore-by-Touch to reach overflowing children consistently
        // regardless of whether native views are enabled (P11 parity).
        val ovScene = SceneState()
        addNode(ovScene, 1, w = 100f, h = 20f, children = intArrayOf(2))
        addNode(ovScene, 2, parentId = 1, kind = KIND_BUTTON, y = 40f, w = 80f, h = 30f, flags = FLAG_PRESSABLE)
        ovScene.roots = intArrayOf(1)
        requireEquals(
            2,
            CanvasAccessibility.hitVirtualAt(ovScene, 30f, 55f, 300f, 300f, nativeViewsEnabled = false),
            "overflowing child under non-clipping parent stays hittable without native views",
        )
        requireEquals(
            2,
            CanvasAccessibility.hitVirtualAt(ovScene, 30f, 55f, 300f, 300f, nativeViewsEnabled = true),
            "overflowing child under non-clipping parent stays hittable with native views",
        )

        // Scrollable-ancestor touch arbitration: vertical drag hands off past slop unless child disallows.
        val scrollArb = SceneState()
        val scrollerArb = addNode(scrollArb, 1, w = 200f, h = 200f, flags = FLAG_SCROLLS, children = intArrayOf(2))
        scrollerArb.contentHeight = 800f
        addNode(scrollArb, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 200f, h = 80f)
        scrollArb.roots = intArrayOf(1)
        val axes = scrollableAncestorAxes(scrollArb, 2)
        requireEquals(SCROLL_MASK_Y, axes, "vertical scrollable ancestor detected")
        requireTrue(!shouldHandoffToAncestorScroll(axes, 2f, 6f, 24f, false)) { "small tap stays in native child" }
        requireTrue(shouldHandoffToAncestorScroll(axes, 4f, 32f, 24f, false)) { "vertical drag past slop hands off to canvas" }
        requireTrue(!shouldHandoffToAncestorScroll(axes, 32f, 4f, 24f, false)) { "horizontal drag does not steal Y-only scroll" }
        requireTrue(!shouldHandoffToAncestorScroll(axes, 4f, 32f, 24f, true)) { "child requestDisallowIntercept keeps drag" }

        // Asymmetric rounded-corner hit testing matches per-corner Path clipping.
        requireTrue(pointOutsideRoundedRect(2f, 2f, 100f, 100f, 24f, 0f, 0f, 0f)) {
            "point outside top-left 24px corner radius must be excluded"
        }
        requireTrue(!pointOutsideRoundedRect(2f, 2f, 100f, 100f, 0f, 24f, 0f, 0f)) {
            "sharp top-left corner admits (2,2) even when top-right is rounded"
        }
        requireTrue(pointOutsideRoundedRect(98f, 2f, 100f, 100f, 0f, 24f, 0f, 0f)) {
            "point outside top-right 24px corner radius must be excluded"
        }
        requireTrue(!pointOutsideRoundedRect(50f, 50f, 100f, 100f, 24f, 24f, 24f, 24f)) {
            "interior point inside rounded rect remains interactive"
        }

        // Effective inert/disabled on offscreen hidden bindings checks effective node.inert,
        // ancestor covered flags, and target-level node.isDisabled (matching CoreEngine).
        val disScene = SceneState()
        val disParent = addNode(disScene, 1, w = 200f, h = 200f, flags = FLAG_DISABLED, children = intArrayOf(2))
        val disNv = addNode(disScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        disScene.roots = intArrayOf(1)
        requireEquals(
            false to false,
            ExactNativeViewHost.resolveEffectiveInertAndDisabled(disScene, disNv),
            "ancestor FLAG_DISABLED does not disable enabled child binding",
        )
        disNv.flags = FLAG_DISABLED
        disParent.inert = true
        requireEquals(
            false to true,
            ExactNativeViewHost.resolveEffectiveInertAndDisabled(disScene, disNv),
            "target-level FLAG_DISABLED applies without overriding Snapshot::inert active-modal escape",
        )
        disNv.inert = true
        requireEquals(
            true to true,
            ExactNativeViewHost.resolveEffectiveInertAndDisabled(disScene, disNv),
            "effective node.inert propagates to hidden binding",
        )

        // CanvasAccessibility excludes KIND_NATIVE_VIEW from virtual node exposure (even with testId/role).
        val axNv = SceneNode(99).apply {
            kind = KIND_NATIVE_VIEW
            testId = "map"
            role = ROLE_BUTTON
            flags = FLAG_PRESSABLE
        }
        requireTrue(!CanvasAccessibility.isExposableNode(axNv)) {
            "CanvasAccessibility.isExposableNode must exclude KIND_NATIVE_VIEW"
        }
        val axBtn = SceneNode(100).apply {
            kind = KIND_BUTTON
            testId = "btn"
            role = ROLE_BUTTON
            flags = FLAG_PRESSABLE
        }
        requireTrue(CanvasAccessibility.isExposableNode(axBtn)) {
            "CanvasAccessibility.isExposableNode keeps regular buttons exposed"
        }

        // Privacy-safe error log redacts raw exception message.
        val secret = "token_super_secret_42"
        val log = ExactNativeViewHost.formatNativeViewErrorLog(
            "map-box",
            "setProps",
            IllegalArgumentException("bad prop $secret"),
        )
        requireTrue(!log.contains(secret)) { "error log must redact raw exception message: $log" }
        requireEquals("native view setProps failed tag=map-box error=IllegalArgumentException", log, "bounded error log")

        // Zero-height gesture override collapses a native view to hidden (matching GestureController.heightOr).
        val zeroHScene = SceneState()
        val zeroParent = addNode(zeroHScene, 1, w = 200f, h = 120f, flags = FLAG_SCROLLS, children = intArrayOf(2))
        val zeroNv = addNode(zeroHScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 60f)
        zeroHScene.roots = intArrayOf(1)
        val zeroHeightSample = GestureController.TransformState().apply { heightOverride = 0f }
        requireEquals(
            null,
            ExactNativeViewHost.projectNativeViewGeometry(zeroHScene, zeroNv) { id ->
                if (id == 2) zeroHeightSample else null
            },
            "heightOverride=0f on native view must collapse projection",
        )
        requireEquals(
            null,
            ExactNativeViewHost.projectNativeViewGeometry(zeroHScene, zeroNv) { id ->
                if (id == 1) zeroHeightSample else null
            },
            "heightOverride=0f on scrollable parent must clip native view to empty",
        )
        requireTrue(
            ExactNativeViewHost.projectNativeViewGeometry(zeroHScene, zeroNv) != null && zeroParent.height == 120f,
        ) { "uncollapsed native view still projects normally" }
    }

    private fun testTicketCaptureOnFailurePartialOverlayHitTestAndLayoutSeq() {
        // 1. Throwing module views getter or factory cancels captured frames()/after() tickets.
        val timers = LinkedHashMap<Runnable, Long>()
        val frames = ArrayDeque<Choreographer.FrameCallback>()
        val ctx = ExactModuleContext(
            postDelayedHook = { ms, r -> timers[r] = ms },
            removeCallbacksHook = { r -> timers.remove(r) },
            scheduleFrameHook = { cb -> frames.addLast(cb) },
            cancelFrameHook = { cb -> frames.remove(cb) },
            postMainHook = { block -> block() },
        )
        var orphanTicks = 0
        var orphanTimers = 0
        val failingShared = SharedNativeModuleState(
            moduleFactory = { c ->
                c.frames { orphanTicks++ }
                c.after(50.0) { orphanTimers++ }
                object : ExactModule(c) {
                    override val views: Map<String, ExactNativeFactory>
                        get() = throw IllegalStateException("views failed after scheduling")
                }
            },
            moduleContext = ctx,
        )
        var threw = false
        try {
            failingShared.ensureModule()
        } catch (_: IllegalStateException) {
            threw = true
        }
        requireTrue(threw) { "throwing views getter must propagate" }
        requireEquals(0, frames.size, "throwing module cancels captured frames() callback")
        requireEquals(0, timers.size, "throwing module cancels captured after() timer")

        var nestedThrew = false
        try {
            ctx.captureTicketsOnFailure {
                ctx.frames { orphanTicks++ }
                ctx.after(20.0) { orphanTimers++ }
                throw IllegalArgumentException("constructor failed")
            }
        } catch (_: IllegalArgumentException) {
            nestedThrew = true
        }
        requireTrue(nestedThrew) { "throwing factory body must propagate" }
        requireEquals(0, frames.size, "throwing factory cancels captured frames() callback")
        requireEquals(0, timers.size, "throwing factory cancels captured after() timer")
        requireEquals(0, orphanTicks, "cancelled frames never tick")
        requireEquals(0, orphanTimers, "cancelled timers never fire")

        // 1b. Per-task worker capture works on a prestarted reusable single-thread executor across
        //     failure and subsequent healthy retry without poisoning the pooled worker thread.
        val prestartedExec = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            // Warm the pooled worker BEFORE any capture scope exists.
            prestartedExec.submit {}.get(5, java.util.concurrent.TimeUnit.SECONDS)
            var preFail = false
            try {
                ctx.captureTicketsOnFailure {
                    prestartedExec.submit(
                        ctx.captureTask(
                            Runnable {
                                ctx.frames { orphanTicks++ }
                                ctx.after(15.0) { orphanTimers++ }
                            },
                        ),
                    ).get(5, java.util.concurrent.TimeUnit.SECONDS)
                    throw IllegalStateException("main threw after prestarted executor subscribed")
                }
            } catch (_: IllegalStateException) {
                preFail = true
            }
            requireTrue(preFail) { "prestarted executor failure must rethrow" }
            requireEquals(0, frames.size, "prestarted executor captured frames() must cancel on throw")
            requireEquals(0, timers.size, "prestarted executor captured after() must cancel on throw")

            // Retry on the SAME prestarted executor must succeed cleanly.
            var preRetryTicket: ExactTicket? = null
            ctx.captureTicketsOnFailure {
                prestartedExec.submit(
                    ctx.captureTask(Runnable { preRetryTicket = ctx.frames { } }),
                ).get(5, java.util.concurrent.TimeUnit.SECONDS)
            }
            requireEquals(1, frames.size, "prestarted executor retry registers frames() cleanly")
            preRetryTicket?.stop()
            requireEquals(0, frames.size, "prestarted retry ticket stops cleanly")
        } finally {
            prestartedExec.shutdownNow()
        }

        // 1c. A lazily started reusable single-thread executor created inside a failing factory
        //     cancels the failed factory's task and NEVER inherits a poisoned failed scope on retry.
        val lazyExec = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val lateReady = java.util.concurrent.CountDownLatch(1)
            val allowLate = java.util.concurrent.CountDownLatch(1)
            lateinit var lateFut: java.util.concurrent.Future<*>
            var lazyFailed = false
            try {
                ctx.captureTicketsOnFailure {
                    lateFut = lazyExec.submit(
                        ctx.captureTask(
                            Runnable {
                                lateReady.countDown()
                                allowLate.await(5, java.util.concurrent.TimeUnit.SECONDS)
                                ctx.frames { orphanTicks++ }
                            },
                        ),
                    )
                    requireTrue(lateReady.await(5, java.util.concurrent.TimeUnit.SECONDS)) { "lazy worker started" }
                    throw IllegalStateException("fail before lazy worker subscribes")
                }
            } catch (_: IllegalStateException) {
                lazyFailed = true
            }
            allowLate.countDown()
            lateFut.get(5, java.util.concurrent.TimeUnit.SECONDS)
            requireTrue(lazyFailed) { "lazy failing scope must propagate" }
            requireEquals(0, frames.size, "late task from failed scope is rejected")

            // Subsequent healthy work on the SAME lazily started thread succeeds (even without captureTask).
            var lazyRetryTicket: ExactTicket? = null
            lazyExec.submit { lazyRetryTicket = ctx.frames { } }.get(5, java.util.concurrent.TimeUnit.SECONDS)
            requireEquals(1, frames.size, "lazily started worker thread is NOT poisoned after earlier failure")
            lazyRetryTicket?.stop()
            requireEquals(0, frames.size, "lazy retry ticket stops cleanly")
        } finally {
            lazyExec.shutdownNow()
        }

        // 1d. Publication-wide capture (outer captureTicketsOnFailure): if binding #1 succeeds
        //     (including a nested captureTask worker) and binding #2 throws in the same publication,
        //     binding #1's tickets are cancelled atomically.
        val nestedExec = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val innerDone = java.util.concurrent.CountDownLatch(1)
            val workerSubscribed = java.util.concurrent.CountDownLatch(1)
            val outerFailedLatch = java.util.concurrent.CountDownLatch(1)
            lateinit var nestedFut: java.util.concurrent.Future<*>
            var outerThrew = false
            try {
                ctx.captureTicketsOnFailure {
                    // Binding #1 succeeds synchronously and schedules a delayed worker task.
                    ctx.captureTicketsOnFailure {
                        ctx.frames { orphanTicks++ }
                        ctx.after(10.0) { orphanTimers++ }
                        nestedFut = nestedExec.submit(
                            ctx.captureTask(
                                Runnable {
                                    requireTrue(innerDone.await(5, java.util.concurrent.TimeUnit.SECONDS)) { "inner done" }
                                    ctx.frames { orphanTicks++ }
                                    workerSubscribed.countDown()
                                    requireTrue(outerFailedLatch.await(5, java.util.concurrent.TimeUnit.SECONDS)) { "outer failed" }
                                    ctx.frames { orphanTicks++ }
                                },
                            ),
                        )
                    }
                    innerDone.countDown()
                    requireTrue(workerSubscribed.await(5, java.util.concurrent.TimeUnit.SECONDS)) {
                        "delayed worker subscribed after inner capture succeeded"
                    }
                    // Binding #2 throws inside the same publication.
                    throw IllegalStateException("binding #2 failed in same publication")
                }
            } catch (_: IllegalStateException) {
                outerThrew = true
            }
            outerFailedLatch.countDown()
            nestedFut.get(5, java.util.concurrent.TimeUnit.SECONDS)
            requireTrue(outerThrew) { "outer capture failure must propagate" }
            requireEquals(0, frames.size, "binding #1 sync & worker frames cancel when binding #2 throws")
            requireEquals(0, timers.size, "binding #1 timers cancel when binding #2 throws")

            // 1e. Succeeded publication settles and detaches captured worker tasks cleanly.
            var settledWorkerTicket: ExactTicket? = null
            var settledFut: java.util.concurrent.Future<*>? = null
            val settledStart = java.util.concurrent.CountDownLatch(1)
            ctx.captureTicketsOnFailure {
                settledFut = nestedExec.submit(
                    ctx.captureTask(
                        Runnable {
                            requireTrue(settledStart.await(5, java.util.concurrent.TimeUnit.SECONDS)) { "settled start" }
                            settledWorkerTicket = ctx.frames { }
                        },
                    ),
                )
            }
            settledStart.countDown()
            settledFut!!.get(5, java.util.concurrent.TimeUnit.SECONDS)
            requireEquals(1, frames.size, "settled worker ticket remains live after successful capture")
            settledWorkerTicket?.stop()
            requireEquals(0, frames.size, "settled worker ticket stops cleanly")
        } finally {
            nestedExec.shutdownNow()
        }
        // 1f. Failed initial publication rolls back a newly created module so retry re-initializes
        //     fresh subscriptions instead of reusing a cached module whose tickets were cancelled.
        var rollbackInitCount = 0
        var rollbackDestroyCount = 0
        val rbFrames = ArrayDeque<Choreographer.FrameCallback>()
        val rbCtx = ExactModuleContext(
            postDelayedHook = { _, _ -> },
            removeCallbacksHook = { _ -> },
            scheduleFrameHook = { cb -> rbFrames.addLast(cb) },
            cancelFrameHook = { cb -> rbFrames.remove(cb) },
            postMainHook = { block -> block() },
        )
        val rbShared = SharedNativeModuleState(
            moduleFactory = { mc ->
                rollbackInitCount++
                mc.frames { }
                object : ExactModule(mc) {
                    override val views: Map<String, ExactNativeFactory> = emptyMap()
                    override fun destroy() {
                        rollbackDestroyCount++
                        if (rollbackDestroyCount == 1) mc.frames { }
                    }
                }
            },
            moduleContext = rbCtx,
        )
        var rbFailed = false
        try {
            rbCtx.captureTicketsOnFailure {
                val hadBefore = rbShared.module != null
                try {
                    rbShared.ensureModule()
                    requireEquals(1, rbFrames.size, "initial module registered frame listener")
                    throw IllegalStateException("binding create failed after module init")
                } catch (t: Throwable) {
                    if (!hadBefore) rbShared.rollbackInitialModule()
                    throw t
                }
            }
        } catch (_: IllegalStateException) {
            rbFailed = true
        }
        requireTrue(rbFailed) { "initial publication failure propagates" }
        requireEquals(0, rbFrames.size, "rolled-back initial module's frame listener cancelled")
        requireEquals(1, rollbackDestroyCount, "rolled-back initial module destroyed")
        requireTrue(rbShared.module == null) { "rolled-back initial module cleared from cache" }
        rbShared.ensureModule()
        requireEquals(2, rollbackInitCount, "retry after rollback creates fresh module")
        requireEquals(1, rbFrames.size, "retried module owns live frame subscription")
        rbShared.close()
        failingShared.close()

        // 2. Partial Contract overlay over KIND_NATIVE_VIEW wins touch and Explore-by-Touch hit
        //    testing, opaque non-exposable overlay returns OPAQUE_BARRIER_SENTINEL (stopping
        //    hover leaks), uncovered native-view area passes through (even inside a scroller),
        //    and rounded-corner cutouts fall through to buttons behind the native view on BOTH
        //    touch and Explore-by-Touch.
        val scene = SceneState().apply { trackNativeViews = true }
        val scroller = addNode(scene, 1, w = 300f, h = 300f, flags = FLAG_SCROLLS, children = intArrayOf(2, 3, 4, 5))
        scroller.contentHeight = 800f
        addNode(scene, 2, parentId = 1, kind = KIND_BUTTON, x = 0f, y = 0f, w = 40f, h = 40f, flags = FLAG_PRESSABLE)
        val nv = addNode(scene, 3, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 200f, h = 200f)
        nv.radiusTL = 30f
        addNode(
            scene,
            4,
            parentId = 1,
            kind = KIND_BUTTON,
            x = 120f,
            y = 120f,
            w = 80f,
            h = 40f,
            flags = FLAG_PRESSABLE,
        ).apply { bgColor = 0xFF224488.toInt() }
        addNode(
            scene,
            5,
            parentId = 1,
            x = 20f,
            y = 130f,
            w = 80f,
            h = 40f,
        ).apply { bgColor = 0xFF112233.toInt() }
        scene.roots = intArrayOf(1)

        val overlayHit = hitTestScene(scene, 0, { null }, 140f, 135f)
        requireEquals(4, overlayHit.pressableId, "partial overlay button wins touch over native view")
        requireEquals(0, overlayHit.nativeViewId, "partial overlay button does not pass touch to native view")
        requireEquals(true, overlayHit.hitAny, "partial overlay sets hitAny for pointer hover/wheel blocking")

        val uncoveredHit = hitTestScene(scene, 0, { null }, 60f, 60f)
        requireEquals(3, uncoveredHit.nativeViewId, "uncovered native view returns nativeViewId for passthrough")
        requireEquals(0, uncoveredHit.pressableId, "uncovered native view does not claim unrelated button")

        val cornerHit = hitTestScene(scene, 0, { null }, 3f, 3f)
        requireEquals(0, cornerHit.nativeViewId, "rounded-corner cutout does not hit native view")
        requireEquals(2, cornerHit.pressableId, "rounded-corner cutout falls through to button behind native view")

        val axOverlay = CanvasAccessibility.hitVirtualAt(scene, 140f, 135f, 300f, 300f)
        requireEquals(4, axOverlay, "Explore-by-Touch hits partial Contract overlay button above native view")
        val axOpaqueInScroller = CanvasAccessibility.hitVirtualAt(
            scene,
            50f,
            150f,
            300f,
            300f,
            includeSentinels = true,
        )
        requireEquals(
            1,
            axOpaqueInScroller,
            "opaque non-exposable overlay inside exposable scroller resolves to scroller instead of leaking to native view",
        )
        // Same opaque non-exposable overlay inside a non-exposable root returns OPAQUE_BARRIER_SENTINEL.
        val nonScrollScene = SceneState().apply { trackNativeViews = true }
        addNode(nonScrollScene, 1, w = 300f, h = 300f, children = intArrayOf(3, 5))
        addNode(nonScrollScene, 3, parentId = 1, kind = KIND_NATIVE_VIEW, w = 200f, h = 200f)
        addNode(nonScrollScene, 5, parentId = 1, x = 20f, y = 130f, w = 80f, h = 40f).apply {
            bgColor = 0xFF112233.toInt()
        }
        nonScrollScene.roots = intArrayOf(1)
        requireEquals(
            CanvasAccessibility.OPAQUE_BARRIER_SENTINEL,
            CanvasAccessibility.hitVirtualAt(nonScrollScene, 50f, 150f, 300f, 300f, includeSentinels = true),
            "opaque non-exposable overlay inside non-exposable root returns OPAQUE_BARRIER_SENTINEL",
        )
        nonScrollScene.nodes[5]!!.bgColor = 0x80112233.toInt()
        requireEquals(
            CanvasAccessibility.OPAQUE_BARRIER_SENTINEL,
            CanvasAccessibility.hitVirtualAt(nonScrollScene, 50f, 150f, 300f, 300f, includeSentinels = true),
            "semi-transparent pointer-events: auto overlay also stops Explore-by-Touch leak to native view",
        )
        val axUncoveredRaw = CanvasAccessibility.hitVirtualAt(
            scene,
            60f,
            60f,
            300f,
            300f,
            includeSentinels = true,
        )
        requireEquals(
            CanvasAccessibility.NATIVE_VIEW_PASSTHROUGH_SENTINEL,
            axUncoveredRaw,
            "uncovered native view returns NATIVE_VIEW_PASSTHROUGH_SENTINEL",
        )
        val axUncovered = CanvasAccessibility.hitVirtualAt(scene, 60f, 60f, 300f, 300f)
        requireEquals(
            android.view.View.NO_ID,
            axUncovered,
            "Explore-by-Touch over uncovered native view inside scroller passes through canvasView",
        )
        val axCorner = CanvasAccessibility.hitVirtualAt(scene, 3f, 3f, 300f, 300f)
        requireEquals(
            2,
            axCorner,
            "Explore-by-Touch rounded-corner cutout falls through to button behind native view",
        )

        // 2b. Target-disabled native view falls through CanvasHitTest to enclosing scroller,
        //     while a disabled (non-inert) ancestor leaves an enabled native child interactive.
        val disabledScene = SceneState().apply { trackNativeViews = true }
        val disabledScroller = addNode(
            disabledScene,
            1,
            w = 300f,
            h = 300f,
            flags = FLAG_SCROLLS,
            children = intArrayOf(2),
        )
        disabledScroller.contentHeight = 800f
        addNode(disabledScene, 2, parentId = 1, w = 200f, h = 200f, flags = FLAG_DISABLED, children = intArrayOf(3))
        val disNvTarget = addNode(disabledScene, 3, parentId = 2, kind = KIND_NATIVE_VIEW, w = 200f, h = 200f)
        disabledScene.roots = intArrayOf(1)
        val ancDisabledHit = hitTestScene(disabledScene, 0, { null }, 50f, 50f)
        requireEquals(3, ancDisabledHit.nativeViewId, "enabled native view under disabled ancestor stays interactive")
        disNvTarget.flags = FLAG_DISABLED
        val disabledHit = hitTestScene(disabledScene, 0, { null }, 50f, 50f)
        requireEquals(0, disabledHit.nativeViewId, "target-disabled native view does not claim nativeViewId")
        requireEquals(1, disabledHit.scrollId, "target-disabled native view falls back to enclosing scroller")

        // 2c. Unified video + native-view underlay paint-order Z stacking (including after reorder).
        val zScene = SceneState().apply { trackNativeViews = true }
        val zRoot = addNode(zScene, 1, w = 300f, h = 300f, children = intArrayOf(10, 20, 30))
        addNode(zScene, 10, parentId = 1, kind = KIND_VIDEO, w = 100f, h = 100f)
        addNode(zScene, 20, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        addNode(zScene, 30, parentId = 1, kind = KIND_VIDEO, w = 100f, h = 100f)
        zScene.roots = intArrayOf(1)
        val z1 = zScene.rootUnderlayStackZ()
        requireEquals(-3f, z1[10], "first video gets lowest negative z")
        requireEquals(-2f, z1[20], "middle native view stacks between videos")
        requireEquals(-1f, z1[30], "last video gets highest negative z behind canvas")
        zScene.nativeViewLayoutSeq++
        requireTrue(zScene.rootUnderlayStackZ() === z1) {
            "rootUnderlayStackZ must reuse cached map across scroll/layout-only increments"
        }
        zRoot.children = intArrayOf(20, 30, 10)
        zScene.nativeViewTopologySeq++
        val z2 = zScene.rootUnderlayStackZ()
        requireEquals(-3f, z2[20], "reordered native view moves to back of combined stack")
        requireEquals(-2f, z2[30], "reordered second video moves to middle")
        requireEquals(-1f, z2[10], "reordered first video moves to front behind canvas")

        // 3. Unrelated MASK_TEXT_STR delta does not bump nativeViewLayoutSeq (O(1) sync fast-exit).
        val textDeltaScene = SceneState().apply {
            trackNativeViews = true
            nativeViewIds = HashSet(4)
        }
        val root = addNode(textDeltaScene, 1, w = 300f, h = 300f, children = intArrayOf(2, 3))
        addNode(textDeltaScene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        textDeltaScene.nativeViewIds!!.add(2)
        val txt = addNode(textDeltaScene, 3, parentId = 1, kind = KIND_TEXT, y = 120f, w = 200f, h = 30f)
        txt.text = "v1"
        textDeltaScene.roots = intArrayOf(1)
        fun applySingleUpdate(rev: Long, nodeId: Int, mask: Int, writePayload: (ByteBuffer) -> Unit) {
            val b = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
            b.putLong(rev).putInt(1).put(0).putInt(1).putInt(1).putInt(0).putInt(0).putInt(1)
            b.putInt(nodeId).put(mask.toByte())
            writePayload(b)
            b.putInt(0).putInt(0).putInt(0).putInt(0)
            val bytes = ByteArray(b.position())
            b.flip()
            b.get(bytes)
            textDeltaScene.applyDelta(bytes)
        }
        val seqBefore = textDeltaScene.nativeViewLayoutSeq
        applySingleUpdate(2L, 3, MASK_TEXT_STR) { b ->
            val v2 = "v2".toByteArray(StandardCharsets.UTF_8)
            b.putInt(v2.size).put(v2)
        }
        requireEquals("v2", textDeltaScene.nodes[3]!!.text, "text updated")
        requireEquals(seqBefore, textDeltaScene.nativeViewLayoutSeq, "unrelated text delta must not bump nativeViewLayoutSeq")

        // 4. Reactive MASK_TEXT_STYLE pointer-events toggle (textFlags bit 5) on BOTH a native
        //    view AND an opaque covering sibling bumps nativeViewLayoutSeq in both directions
        //    without bumping nativeViewTopologySeq, keeping occlusion state in sync.
        fun applyTextFlags(rev: Long, nodeId: Int, flags: Int) {
            applySingleUpdate(rev, nodeId, MASK_TEXT_STYLE) { b ->
                b.putInt(0).putFloat(16f).putShort(400).putFloat(0f).put(0)
                b.put(flags.toByte()).putFloat(1f).put(0).putShort(0)
            }
        }
        val topoBefore = textDeltaScene.nativeViewTopologySeq
        applyTextFlags(3L, 2, 32)
        val seqAfterNone = textDeltaScene.nativeViewLayoutSeq
        requireEquals(true, textDeltaScene.nodes[2]!!.isPointerNone, "pointer-events: none applied")
        requireTrue(seqAfterNone > seqBefore) {
            "reactive pointer-events: none on native view must bump nativeViewLayoutSeq"
        }
        requireEquals(
            topoBefore,
            textDeltaScene.nativeViewTopologySeq,
            "reactive pointer-events change must not bump nativeViewTopologySeq",
        )
        applyTextFlags(4L, 2, 0)
        val seqAfterAuto = textDeltaScene.nativeViewLayoutSeq
        requireEquals(false, textDeltaScene.nodes[2]!!.isPointerNone, "pointer-events: auto restored")
        requireTrue(seqAfterAuto > seqAfterNone) {
            "reactive pointer-events: auto on native view must bump nativeViewLayoutSeq"
        }
        requireEquals(
            topoBefore,
            textDeltaScene.nativeViewTopologySeq,
            "restoring pointer-events: auto must not bump nativeViewTopologySeq",
        )

        // Add opaque covering sibling (node 4) over native view (node 2) and toggle its pointer-events.
        textDeltaScene.nodes[1]!!.children = intArrayOf(2, 3, 4)
        addNode(textDeltaScene, 4, parentId = 1, kind = KIND_BOX, x = 0f, y = 0f, w = 100f, h = 40f).bgColor = 0xFF000000.toInt()
        requireTrue(
            textDeltaScene.coveredByLaterSibling(
                2, 0f, 0f, 100f, 40f,
                strictOpaqueUnrounded = true,
                requirePointerOpaque = true,
            ),
        ) { "opaque pointer-events: auto sibling covers native view" }
        val seqBeforeOverlay = textDeltaScene.nativeViewLayoutSeq
        val topoBeforeOverlay = textDeltaScene.nativeViewTopologySeq
        applyTextFlags(5L, 4, 32)
        val seqAfterOverlayNone = textDeltaScene.nativeViewLayoutSeq
        requireTrue(seqAfterOverlayNone > seqBeforeOverlay) {
            "overlay sibling pointer-events: auto -> none must bump nativeViewLayoutSeq"
        }
        requireEquals(topoBeforeOverlay, textDeltaScene.nativeViewTopologySeq, "overlay bit-5 must not bump topologySeq")
        requireTrue(
            !textDeltaScene.coveredByLaterSibling(
                2, 0f, 0f, 100f, 40f,
                strictOpaqueUnrounded = true,
                requirePointerOpaque = true,
            ),
        ) { "pointer-events: none overlay sibling must uncover native view" }
        applyTextFlags(6L, 4, 0)
        requireTrue(textDeltaScene.nativeViewLayoutSeq > seqAfterOverlayNone) {
            "overlay sibling pointer-events: none -> auto must bump nativeViewLayoutSeq"
        }
        requireEquals(topoBeforeOverlay, textDeltaScene.nativeViewTopologySeq, "restoring overlay bit-5 must not bump topologySeq")
        requireTrue(
            textDeltaScene.coveredByLaterSibling(
                2, 0f, 0f, 100f, 40f,
                strictOpaqueUnrounded = true,
                requirePointerOpaque = true,
            ),
        ) { "restoring overlay sibling pointer-events: auto must re-cover native view" }
        // Opaque-to-opaque ancestor MASK_PAINT update must bump nativeViewLayoutSeq for backdrop refresh.
        root.bgColor = 0xFF0000FF.toInt()
        val seqBeforeBg = textDeltaScene.nativeViewLayoutSeq
        applySingleUpdate(7L, 1, MASK_PAINT) { b ->
            b.putInt(0xFF112233.toInt())
            repeat(4) { b.putFloat(0f) }
            repeat(4) { b.putInt(0) }
            repeat(4) { b.putFloat(0f) }
        }
        requireTrue(textDeltaScene.nativeViewLayoutSeq > seqBeforeBg) { "opaque-to-opaque ancestor MASK_PAINT change bumps nativeViewLayoutSeq" }
        requireTrue(root.id == 1) { "root alive" }
    }
}
