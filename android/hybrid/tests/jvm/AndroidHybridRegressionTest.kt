package exact.android

import exact.android.images.ImageCacheKey
import exact.android.images.ImageStore
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

internal fun requireHybridTrue(condition: Boolean, message: () -> String) {
    if (!condition) throw AssertionError(message())
}

internal fun requireHybridEquals(expected: Any?, actual: Any?, label: String) {
    if (expected != actual) {
        throw AssertionError("$label: expected <$expected>, got <$actual>")
    }
}

internal fun requireThrows(label: String, block: () -> Unit) {
    var threw = false
    try {
        block()
    } catch (_: IllegalStateException) {
        threw = true
    } catch (_: IllegalArgumentException) {
        threw = true
    }
    requireHybridTrue(threw) { "$label: expected fail-closed exception" }
}

/**
 * JVM regression suite covering:
 * 1. `SceneState` recycled node cleanup, strict `ENTR`/`AXVL`/UTF-8/reorder wire decoding, and
 *    gesture ancestor updates on reparenting.
 * 2. `Tier2Host.applyTail` failing closed on truncated/negative `EXGL` tails without mutating state.
 * 3. `ExactFontRegistry` font-stack fallback resolution and `ImageStore.Flight` cancellation /
 *    late-demand / non-permanent `422` backoff behavior.
 * 4. `ExactWorldHost` unattached vs closed postMessage semantics.
 * 5. Wave 3 accessibility wire decoding, modal/sheet escape across hit-testing and ripples,
 *    ARIA role/state mapping, and `LiveRegionTracker` cadence and occlusion rules.
 */
object AndroidHybridRegressionTest {
    @JvmStatic
    fun main(args: Array<String>) {
        if (args.singleOrNull() == "owner-delivery") {
            testOwnerDelivery()
            println("Owner delivery passed")
            return
        }
        testMeasurementKeepRules(java.io.File(args.single()).readText())
        testUnboxedFieldDispatch()
        testFieldResults()
        testOwnerGateCommands()
        testOwnerResultsBeforeDraw()
        testVectorIconReuse()
        val raw = "demo://open/a?token=+&next=%2F#é"
        val template = "/inbox?received=%s"
        requireHybridEquals(
            "/inbox?received=demo%3A%2F%2Fopen%2Fa%3Ftoken%3D%2B%26next%3D%252F%23%C3%A9",
            exactProtocolRoute(raw, template, restored = false),
            "one incoming URI is one encoded value",
        )
        requireHybridEquals(null, exactProtocolRoute(raw, null, false), "unclaimed scheme")
        requireHybridEquals(null, exactProtocolRoute(raw, template, true), "restoration cannot replay a launch")
        testNativeButtonCaption()
        testPickerButtons { emptyScene().bytes() }
        testListReveals { emptyScene() }
        testRecycledNodeDropsText()
        testTruncatedEntriesTailThrowsFailClosed()
        testTruncatedExglTailThrowsWithoutMutatingTier2Host()
        testReparentedGesture()
        testCanvasMotion()
        testTranslationHitTargets()
        testParagraphRuns()
        testSingleLineStyleChanges()
        testPlainLineWidth()
        // A 40px trailing span puts the baseline below the requested 20px line box.
        requireHybridEquals(48f, paragraphHeight(48, 1, 20f, true, true), "retain the larger run's descent")
        requireHybridEquals(71f, paragraphHeight(71, 2, 20f, true, true), "retain wrapped extents")
        requireHybridEquals(60f, paragraphHeight(48, 2, 30f, true, true), "retain extra leading")
        requireHybridEquals(20f, paragraphHeight(24, 1, 20f, true, false), "plain text uses explicit height")
        requireHybridEquals(48f, paragraphHeight(48, 1, 20f, false, true), "natural height")
        testShortLineHeightBaselineMetrics()
        testFontStackGenericBeforeBundledDoesNotInvert()
        testImageFlightCancelBeforeHandleInstallAndLateDemandHandshake()
        ImageEventsTest.run()
        testWorldHostDistinguishesUnattachedFromClosed()
        testFocusScopeAndCoverDetection()
        testScrollReportAxis()
        testScrollSnap()
        testQuietScrollWakeSuppression()
        testBidiUtf16SelectionPreservation()
        testTextareaViewport()
        testFieldReveal()
        testFieldBackgroundAndAutofocus()
        testWholeDeltaPreservesScrollAcrossSameGenAndDropsOnRenewal()
        testKeptSnapshotReplacement()
        testRootSettingsEntry()
        testNativeViewAndVideoGeometryProjectionParity()
        testDialogSheetDetentsAndGrabber()
        testGrowingFieldSizing()
        Wave3AccessibilityTest.runAll()
        println("AndroidHybridRegressionTest passed")
    }

    private fun testRootSettingsEntry() {
        check(ROOT_SETTINGS)
        val type = SettingsNative::class.java
        val entry = type.getDeclaredMethod("createApp", ByteArray::class.java)
        check(java.lang.reflect.Modifier.isNative(entry.modifiers))
        check(!java.lang.reflect.Modifier.isStatic(entry.modifiers))
        check(entry.returnType == Long::class.javaPrimitiveType)
        val callback = type.getDeclaredMethod(
            "setting", String::class.java, String::class.java, Int::class.javaPrimitiveType,
        )
        check(callback.returnType == String::class.java)

        val entries = mutableMapOf<String, Any>("wrong" to 4, "large" to "12345")
        var pending: Pair<String, String>? = null
        var applied = 0
        val editorType = android.content.SharedPreferences.Editor::class.java
        val editor = java.lang.reflect.Proxy.newProxyInstance(
            type.classLoader, arrayOf(editorType),
        ) { proxy, method, args ->
            when (method.name) {
                "putString" -> {
                    pending = (args[0] as String) to (args[1] as String)
                    proxy
                }
                "apply" -> {
                    val (key, value) = checkNotNull(pending)
                    entries[key] = value
                    pending = null
                    applied++
                    null
                }
                else -> error("unexpected editor call: $method")
            }
        }
        val preferencesType = android.content.SharedPreferences::class.java
        val preferences = java.lang.reflect.Proxy.newProxyInstance(
            type.classLoader, arrayOf(preferencesType),
        ) { _, method, args ->
            when (method.name) {
                "edit" -> editor
                "getString" -> entries[args[0] as String] as String?
                else -> error("unexpected preference call: $method")
            }
        } as android.content.SharedPreferences
        val store = SettingsNative(preferences)
        check(store.setting("missing", null, 4) == null)
        check(store.setting("wrong", null, 4) == null)
        check(store.setting("large", null, 4) == null)
        check(applied == 0)
        store.setting("value", "null", 4)
        check(applied == 1)
        check(SettingsNative(preferences).setting("value", null, 4) == "null")
    }

    private fun testUnboxedFieldDispatch() {
        for (name in listOf("onDispatchText", "onDispatchSubmit")) {
            val dispatch = ExactFieldHost::class.java.getDeclaredField(name).type
            val params = dispatch.declaredMethods.single { it.name == "invoke" }.parameterTypes
            check(params[0] == Int::class.java && params[1] == Long::class.java &&
                params[2] == Int::class.java && params[4] == Boolean::class.java
            ) { "Boxed field dispatch in $name: ${params.toList()}" }
            val result = params.last().declaredMethods.single { it.name == "invoke" }
            check(result.parameterTypes.contentEquals(arrayOf(Int::class.java, Boolean::class.java, Boolean::class.java))) {
                "Boxed field result in $name: $result"
            }
        }
    }

    private fun testOwnerGateCommands() {
        val owner = OwnerGate("commands")
        val seen = mutableListOf<Int>()
        val closed = CountDownLatch(1)
        val first = Runnable { seen.add(1) }
        try {
            check(owner.post(first))
            owner.execute { seen.add(2) }
            check(owner.post { seen.add(3) })
        } finally {
            owner.close {
                seen.add(4)
                closed.countDown()
            }
        }
        check(!owner.post(first))
        check(owner.submitSync { 5 } == null)
        check(closed.await(5, TimeUnit.SECONDS))
        requireHybridEquals(listOf(1, 2, 3, 4), seen, "owner commands before teardown")
    }

    private fun testFieldResults() {
        var destroyed = false
        val fields = FieldResults { destroyed }
        val messages = ArrayDeque<Runnable>()
        val results = OwnerResults { messages.addLast(it) }
        val seen = mutableListOf<Triple<Int, Boolean, Boolean>>()
        fun send(seq: Long, gen: Int, accepted: Boolean, queued: Boolean) {
            results.post(fields.Result(seq, gen, accepted, queued) { g, a, q -> seen.add(Triple(g, a, q)) })
        }
        send(0, 5, false, true)
        send(21, 6, true, false)
        send(21, 7, false, false)
        send(22, 8, true, true)
        check(seen.isEmpty())
        results.beforeDraw()
        fields.flushThrough(20)
        check(seen == listOf(Triple(5, false, true)))
        fields.flushThrough(21)
        fields.flushThrough(21)
        check(seen == listOf(Triple(5, false, true), Triple(6, true, false), Triple(7, false, false)))
        fields.flushThrough(22)
        check(seen.size == 4 && seen.last() == Triple(8, true, true))
        messages.removeFirst().run()
        send(0, 9, true, false)
        send(23, 10, true, false)
        destroyed = true
        messages.removeFirst().run()
        fields.flushThrough(23)
        check(seen.size == 4)
    }

    private fun testOwnerResultsBeforeDraw() {
        val messages = ArrayDeque<Runnable>()
        val results = OwnerResults { messages.addLast(it) }
        val seen = mutableListOf<Int>()
        results.post { seen.add(1) }
        results.post {
            seen.add(2)
            results.post { seen.add(3) }
        }
        results.beforeDraw()
        requireHybridEquals(listOf(1, 2), seen, "take only the ready results")
        requireHybridEquals(2, messages.size, "one wake for each group")
        messages.removeFirst().run()
        requireHybridEquals(listOf(1, 2), seen, "an old wake cannot take the next group")
        messages.removeFirst().run()
        requireHybridEquals(listOf(1, 2, 3), seen, "deliver without a frame")
        results.beforeDraw()
        requireHybridEquals(listOf(1, 2, 3), seen, "a late frame cannot repeat a result")
        results.post {
            results.post { seen.add(5) }
            seen.add(4)
        }
        messages.removeFirst().run()
        requireHybridEquals(listOf(1, 2, 3, 4), seen, "no recursive dispatch")
        results.beforeDraw()
        messages.removeFirst().run()
        requireHybridEquals(listOf(1, 2, 3, 4, 5), seen, "frame and handler complete once")
        requireHybridTrue(messages.isEmpty()) { "a quiet frame scheduled work" }
    }

    // Run with "owner-delivery" on Android. The host SDK supplies only a stub queue.
    private fun testOwnerDelivery() {
        val thread = android.os.HandlerThread("owner-delivery")
        thread.start()
        try {
            fun order(handler: android.os.Handler): List<Int> {
                val seen = mutableListOf<Int>()
                val done = CountDownLatch(2)
                for (id in 1..2) {
                    lateinit var message: android.os.Message
                    message = android.os.Message.obtain(handler, Runnable {
                        seen.add(if (message.isAsynchronous) id else -id)
                        done.countDown()
                    })
                    requireHybridTrue(handler.sendMessage(message)) { "queue refused delivery" }
                }
                requireHybridTrue(done.await(2, TimeUnit.SECONDS)) { "delivery timed out" }
                return seen
            }
            val looper = thread.looper
            requireHybridEquals(listOf(-1, -2), order(android.os.Handler(looper)), "ordinary handler")
            requireHybridEquals(listOf(1, 2), order(presentationHandler(looper)), "owner delivery")
        } finally {
            thread.quitSafely()
            thread.join(2000)
        }
    }

    private fun testKeptSnapshotReplacement() {
        val dir = Files.createTempDirectory("exact-kept").toFile()
        val store = ExactKeptStore(dir)
        val release = CountDownLatch(1)
        val drained = CountDownLatch(1)
        val first = "EXKP-v1".toByteArray()
        val next = "EXKP-v2".toByteArray()
        fun checkFirst(label: String) {
            requireHybridTrue(first.contentEquals(store.read())) { "$label lost the previous snapshot" }
            requireHybridEquals(listOf("exact-kept.bin"), dir.list()?.toList(), "$label cleanup")
        }
        try {
            requireHybridTrue(store.writeAtomically(1, first)) { "initial kept snapshot failed" }
            var synced = false
            var triedRename = false
            val replaced = store.writeAtomically(
                1,
                next,
                syncFile = {
                    it.fd.sync()
                    synced = true
                },
                renameFile = { tmp, _ ->
                    triedRename = true
                    requireHybridTrue(synced && next.contentEquals(tmp.readBytes())) { "published before sync" }
                    false
                },
            )
            requireHybridTrue(triedRename && !replaced) { "rename failure went undetected" }
            checkFirst("failed rename")
            val unsynced = store.writeAtomically(1, next, syncFile = { throw IOException("sync failed") })
            requireHybridEquals(false, unsynced, "failed sync")
            checkFirst("failed sync")
            requireHybridEquals(false, store.writeAtomically(1, byteArrayOf()), "empty snapshot")
            requireHybridEquals(false, store.writeAtomically(1, ByteArray(512 * 1024 + 1)), "oversized snapshot")
            checkFirst("invalid input")

            // Hold the writer until shutdown returns, then observe the queue through its last accepted task.
            var released = false
            requireHybridTrue(store.execute { released = release.await(5, TimeUnit.SECONDS) }) { "writer unavailable" }
            store.writeAsync(1, next)
            requireHybridTrue(store.execute { drained.countDown() }) { "drain marker rejected" }
            store.shutdown()
            requireHybridEquals(false, store.execute {}, "work after shutdown")
            checkFirst("blocked writer")
            release.countDown()
            requireHybridTrue(drained.await(5, TimeUnit.SECONDS) && released) { "accepted work failed to drain" }
            dir.resolve("exact-kept.1.orphan.tmp").writeText("partial")
            requireHybridTrue(next.contentEquals(store.read())) { "lost the accepted snapshot or read a torn file" }
        } finally {
            release.countDown()
            store.shutdown()
            dir.deleteRecursively()
        }
    }

    private fun emptyScene(): ByteBuffer {
        val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
        buf.putLong(1L) // revision
        buf.putInt(1) // generation
        buf.put(1.toByte()) // whole
        // Counts for roots, removals, renewals, nodes, gestures, removed gestures, styles and reorders.
        repeat(8) { buf.putInt(0) }
        return buf
    }

    private fun ByteBuffer.bytes() = array().copyOf(position())

    private fun testVectorIconReuse() {
        val cache = VectorIconCache<Any>()
        val record = Any()
        var paints = 0
        fun icon(
            source: Any = record,
            width: Float = 42.25f,
            height: Float = 40f,
            dark: Boolean = false,
            ink: Int = -1,
            part: Int = 0,
        ) = cache.raster(source, width, height, dark, ink, part) { paints++ }

        val first = checkNotNull(icon())
        requireHybridEquals(43, first.width, "include the trailing partial pixel")
        requireHybridTrue(icon() === first && paints == 1) { "aliases should share one raster" }
        requireHybridTrue(icon(Any()) !== first && icon(dark = true) !== first && icon(ink = 0) !== first) {
            "geometry, scheme and currentColor must each invalidate pixels"
        }
        requireHybridTrue(icon(part = -1) !== first && icon() === first) {
            "a changed part paint must leave the original variant intact"
        }
        requireHybridTrue(icon(width = 42.5f) !== first && icon(height = 39.75f) !== first) {
            "the viewport can change without the bitmap dimensions changing"
        }
        requireHybridEquals(null, icon(width = 512f), "large vectors stay on the path renderer")
        requireHybridEquals(null, icon(height = Float.NaN), "invalid height cannot allocate a bitmap")
        repeat(32) { icon(ink = it) }
        requireHybridTrue(icon() !== first) { "old variants must be evicted" }
        val last = icon()
        cache.clear()
        requireHybridTrue(icon() !== last) { "scene clear must release rasters" }
    }

    private fun testNativeButtonCaption() {
        val scene = SceneState()
        val button = SceneNode(1).apply { kind = KIND_BUTTON; children = intArrayOf(7, 6, 2, 3, 4, 5) }
        val first = SceneNode(2).apply { kind = KIND_TEXT; text = "           Save\t" }
        scene.nodes[2] = first
        scene.nodes[3] = SceneNode(3).apply { kind = KIND_TEXT; text = "draft\n" }
        scene.nodes[4] = SceneNode(4).apply { kind = KIND_TEXT; text = "laid out"; width = 60f }
        scene.nodes[5] = SceneNode(5).apply { kind = KIND_FIELD; text = "private" }
        val icon = SceneNode(6).apply { kind = KIND_IMAGE; imageUrl = "exact-vec:0,0,24,24,1:M0,0Z" }
        scene.nodes[6] = icon
        scene.nodes[7] = SceneNode(7).apply { kind = KIND_TEXT; text = " \t " }
        val caption = scene.buttonCaption(button)
        requireHybridEquals(first, caption.face, "title font")
        requireHybridEquals("Save draft", caption.title.toString(), "native title")
        requireHybridEquals(icon, caption.symbol, "native symbol")
        requireHybridEquals(true, caption.leading, "leading symbol")
        button.children = intArrayOf(2, 3, 4, 5, 6)
        first.text = "Save"
        val name = StringBuilder()
        scene.descendantText(button, name)
        requireHybridEquals("Save draft\n laid out", name.toString(), "accessible name")
        first.flags = FLAG_AX_HIDDEN
        scene.descendantText(button, name.clear())
        requireHybridEquals("draft\n laid out", name.toString(), "hidden from accessibility")
        requireHybridEquals("Save draft", scene.buttonCaption(button).title.toString(), "still visible")
        requireHybridEquals(false, scene.buttonCaption(button).leading, "trailing symbol")
        icon.width = 18f
        requireHybridEquals(null, scene.buttonCaption(button).symbol, "image with its own box")
        icon.width = 0f
        icon.imageUrl = ""
        requireHybridEquals(null, scene.buttonCaption(button).symbol, "unavailable symbol")
        scene.nodes.getValue(3).flags = FLAG_COVERED
        requireHybridEquals("Save", scene.buttonCaption(button).title.toString(), "display none")
        scene.descendantText(button, name.clear())
        requireHybridEquals("laid out", name.toString(), "hidden subtree contributes no name")

        button.kind = KIND_PRESSABLE
        button.children = intArrayOf(4)
        first.flags = 0
        val paragraph = scene.nodes.getValue(4)
        paragraph.text = ""
        paragraph.children = intArrayOf(2, 3)
        first.text = "Re"
        scene.nodes.getValue(3).apply { flags = 0; text = "try\n" }
        scene.descendantText(button, name.clear())
        requireHybridEquals("Retry\n", name.toString(), "inline styles keep words and line breaks intact")
        first.text = "Please "
        scene.nodes[8] = SceneNode(8).apply { kind = KIND_TEXT; text = "Error." }
        button.children = intArrayOf(8, 4)
        scene.descendantText(button, name.clear())
        requireHybridEquals("Error. Please try\n", name.toString(), "separate labels and keep authored spaces")

        val field = SceneNode(9).apply { kind = KIND_FIELD; text = "private"; children = intArrayOf(8) }
        scene.nodes[9] = field
        button.children = intArrayOf(9)
        scene.descendantText(button, name.clear())
        requireHybridEquals("", name.toString(), "field subtree excluded from button name")
        requireHybridEquals("", scene.buttonCaption(button).title.toString(), "field subtree excluded from paint")
        scene.descendantText(field, name.clear())
        requireHybridEquals("", name.toString(), "field root excluded from descendant text")
    }

    private fun testRecycledNodeDropsText() {
        val scene = SceneState()
        val old = SceneNode(1).apply { text = "Note" }
        scene.nodes[old.id] = old
        scene.applyDelta(emptyScene().bytes())
        requireHybridTrue(old.text.isEmpty()) { "Pooled node kept removed text" }
    }

    private fun testTruncatedEntriesTailThrowsFailClosed() {
        // Construct a delta whose ENTR tail claims count=2 entries (72 bytes) but provides only 36 bytes.
        val buf = emptyScene()
        buf.putInt(ENTRIES_TAIL_MAGIC)
        buf.putInt(2) // count = 2
        // Write only 1 entry (36 bytes), truncating entry 2.
        buf.putLong(10L) // visit
        buf.putInt(1) // nodeId
        buf.putInt(0) // outlet
        buf.putFloat(0f) // colX
        buf.putFloat(0f) // colW
        buf.putInt(0) // order
        buf.putInt(0) // modalGroup
        buf.put(0.toByte()) // column
        buf.put(0.toByte()) // presentation
        buf.put(1.toByte()) // flags
        buf.put(0.toByte()) // pad
        requireThrows("truncated ENTR tail") {
            SceneState().applyDelta(buf.bytes())
        }
        requireThrows("ENTR magic with missing count") {
            SceneState().applyDelta(emptyScene().putInt(ENTRIES_TAIL_MAGIC).bytes())
        }
    }

    private fun testTruncatedExglTailThrowsWithoutMutatingTier2Host() {
        val scene = SceneState()
        val node = SceneNode(42)
        scene.nodes[42] = node
        val host = Tier2Host()

        // First apply a valid EXGL tail so host holds an entry for node 42.
        val good = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
        good.putInt(ExglWire.TAIL_MAGIC)
        good.putInt(1) // 1 face
        good.putInt(0)
        val fBytes = "sans-serif".toByteArray(Charsets.UTF_8)
        good.putInt(fBytes.size)
        good.put(fBytes)
        good.putInt(1) // 1 update
        good.putInt(42)
        val wBytes = "valid-wire".toByteArray(Charsets.UTF_8)
        good.putInt(wBytes.size)
        good.put(wBytes)
        good.putInt(0) // 0 removed
        good.flip()
        var dirtyCount = 0
        host.applyTail(good, scene) { dirtyCount++ }
        requireHybridEquals(1, dirtyCount, "valid EXGL tail marks node dirty")

        // Now feed a truncated EXGL tail (claims 1 update + 1 removal, truncated before removal id).
        val bad = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
        bad.putInt(ExglWire.TAIL_MAGIC)
        bad.putInt(0) // 0 faces
        bad.putInt(1) // 1 update
        bad.putInt(42)
        val w2 = "corrupt-overwrite".toByteArray(Charsets.UTF_8)
        bad.putInt(w2.size)
        bad.put(w2)
        bad.putInt(1) // claims 1 removed id, but 0 bytes follow!
        bad.flip()
        var badDirty = 0
        requireThrows("truncated EXGL tail") {
            host.applyTail(bad, scene) { badDirty++ }
        }
        requireHybridEquals(0, badDirty, "truncated EXGL tail must not mutate node state before failing")

        // Negative faceCount must also throw rather than returning silently.
        val neg = ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
        neg.putInt(ExglWire.TAIL_MAGIC)
        neg.putInt(-1)
        neg.flip()
        requireThrows("negative EXGL face count") {
            host.applyTail(neg, scene) {}
        }
    }

    private fun testPlainLineWidth() {
        val scratch = CharArray(64)
        for (line in listOf(" W~", "Affi", "V".repeat(64), "X")) {
            var calls = 0
            val result = plainLineWidth(line, scratch, { error("missed short line") }) { chars, size ->
                check(chars === scratch)
                check(String(chars, 0, size) == line)
                calls++
                13.125f
            }
            check(calls == 1 && result == 14f)
        }
        check(plainLineWidth("AV", scratch, { error("short line") }) { _, _ -> 12f } == 12f)
        for (line in listOf("", "X".repeat(65), "a\tb", "a\nb", "\r", "\u007f", "é", "א", "e\u0301", "🏔")) {
            var calls = 0
            val width = plainLineWidth(line, scratch, {
                check(it === line)
                calls++
                9f
            }) { _, _ -> error("ineligible line") }
            check(calls == 1 && width == 9f)
        }
    }

    private fun testSingleLineStyleChanges() {
        val scene = SceneState()
        val label = SceneNode(1).apply {
            kind = KIND_TEXT
            text = "A line\nwith several words"
        }
        scene.nodes[1] = label
        fun style(flags: Int, lines: Int = 0) {
            label.singleLineState = 2
            val buf = ByteBuffer.allocate(96).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(1L).putInt(1).put(0.toByte())
            buf.putInt(1).putInt(1).putInt(0).putInt(0)
            buf.putInt(1).putInt(1).put(MASK_TEXT_STYLE.toByte())
            buf.putInt(0).putFloat(16f).putShort(400.toShort()).putFloat(24f)
            buf.put(0.toByte()).put(flags.toByte()).putFloat(1f).put(0.toByte()).putShort(0.toShort())
            if (lines > 1) buf.putInt(lines)
            repeat(4) { buf.putInt(0) }
            scene.applyDelta(buf.bytes())
            requireHybridEquals(if (label.singleLine) 1 else lines, label.maxLines, "line limit")
            requireHybridEquals(0, label.singleLineState, "discard the previous wrap decision")
        }
        style(0xcf)
        check(label.singleLine && label.ellipsize && label.italic && label.tabularNums)
        requireHybridEquals("A line with several words", label.layoutText(label.text), "single line")
        style(0x4f)
        check(label.singleLine && !label.ellipsize)
        style(0x8f, 2)
        style(0x8f, 3)
        check(!label.singleLine && label.ellipsize)
        requireHybridEquals(label.text, label.layoutText(label.text), "keep hard breaks")
        style(0x0f)
        check(!label.singleLine && !label.ellipsize)
        requireHybridEquals("A line\nwith several words", label.layoutText(label.text), "normal wrapping")
    }

    // JNI looks these methods up by name. R8 sees no caller in a plain app.
    private fun testMeasurementKeepRules(source: String) {
        val rules = source.lineSequence().joinToString(" ") { it.substringBefore('#') }
        fun checkMethod(owner: Class<*>, name: String) {
            val method = owner.declaredMethods.single { it.name == name }
            val arguments = method.parameterTypes.joinToString { it.typeName }
            val signature = "public void $name($arguments);"
            val members = rules.substringAfter("class ${owner.name} {", "").substringBefore('}')
            requireHybridTrue(signature.filterNot(Char::isWhitespace) in members.filterNot(Char::isWhitespace)) {
                "R8 must keep $signature in ${owner.name}"
            }
        }
        checkMethod(TextMeasurer::class.java, "measure")
        checkMethod(PlanTextMeasurer::class.java, "measureRuns")
    }

    private fun testParagraphRuns() {
        val scene = SceneState()
        val paragraph = SceneNode(1).apply { kind = KIND_TEXT; children = intArrayOf(2, 3, 6) }
        scene.nodes[2] = SceneNode(2).apply { kind = KIND_TEXT; text = "Join" }
        scene.nodes[3] = SceneNode(3).apply { kind = KIND_TEXT; children = intArrayOf(4, 5) }
        scene.nodes[4] = SceneNode(4).apply { kind = KIND_TEXT; text = "ed" }
        scene.nodes[5] = SceneNode(5).apply { kind = KIND_TEXT; text = " 📚"; flags = FLAG_AX_HIDDEN }
        scene.nodes[6] = SceneNode(6).apply { kind = KIND_TEXT; text = "hidden"; flags = FLAG_COVERED }
        val painted = buildString { scene.textRuns(paragraph, accessible = false) { append(it.text) } }
        requireHybridEquals("Joined 📚", painted, "paint nested runs in order")
        requireHybridEquals("Joined", scene.paragraphText(paragraph), "no synthetic spaces or hidden text")

        val blue = 0xff0000ff.toInt()
        val run = scene.nodes.getValue(4)
        paragraph.textFlags = 16
        paragraph.textColor = blue
        requireHybridEquals(blue, run.paragraphInk(paragraph.paragraphInk(0)), "absent run ink inherits blue")
        run.textFlags = 16
        requireHybridEquals(0, run.paragraphInk(blue), "explicit transparent run keeps zero")
        paragraph.textColor = 0
        run.textFlags = 0
        requireHybridEquals(0, run.paragraphInk(paragraph.paragraphInk(blue)), "absent run ink inherits transparent")
    }

    private fun testTranslationHitTargets() {
        val scene = SceneState()
        val root = SceneNode(1).apply {
            width = 40f; height = 30f; children = intArrayOf(2)
        }
        val child = SceneNode(2).apply {
            parentId = 1; width = 20f; height = 20f
            flags = FLAG_PRESSABLE or FLAG_AX_LIVE_POLITE
        }
        scene.nodes[1] = root
        scene.nodes[2] = child
        fun translate(tx: Float, percent: Float, angle: Float? = null, count: Int = 1) {
            val delta = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
            delta.putLong(1).putInt(1).put(0.toByte()).put(ByteArray(32))
            delta.putInt(0x45585446).put((if (angle == null) 0 else 2).toByte()).putInt(0).putInt(count).putInt(2)
            delta.putFloat(tx).putFloat(0f).putFloat(percent).putFloat(0f).putFloat(0f)
            if (angle != null) delta.putFloat(angle)
            scene.applyDelta(delta.bytes())
        }
        val sample = GestureController.TransformState().apply { tx = 3f }
        fun hit(x: Float, y: Float = 5f) = hitTestScene(scene, 1, {
            scene.transforms.visual(it, if (it == 2) sample else null)
        }, x, y).pressableId
        translate(40f, 50f)
        check(hit(8f) == 0 && hit(54f) == 2 && hit(52f) == 0)
        root.clipEnabled = true
        check(hit(54f) == 0)
        root.clipEnabled = false
        child.textFlags = 0x20
        check(hit(54f) == 0 && child.isAxLivePolite)
        child.textFlags = 0x10
        check(hit(54f) == 2 && child.hasTextColor)
        requireThrows("nonfinite translation") { translate(Float.NaN, 0f) }
        translate(0f, 0f)
        check(hit(8f) == 2 && hit(54f) == 0)
        // Percentage-only EXTF updates must mark axTopologyChanged so TalkBack refreshes bounds.
        scene.trackAccessibilityChanges = true
        scene.axTopologyChanged = false
        translate(0f, 25f)
        requireHybridTrue(scene.axTopologyChanged) { "initial percentage-only EXTF update marks axTopologyChanged" }
        scene.axTopologyChanged = false
        translate(0f, 75f)
        requireHybridTrue(scene.axTopologyChanged) { "subsequent percentage-only EXTF update marks axTopologyChanged" }
        scene.axTopologyChanged = false
        translate(0f, 75f)
        requireHybridTrue(!scene.axTopologyChanged) { "no-op identical EXTF update does not spuriously mark axTopologyChanged" }
        child.width = 40f
        child.height = 10f
        translate(0f, 0f, -45f)
        scene.axTopologyChanged = false
        translate(0f, 0f, -90f)
        requireHybridTrue(scene.axTopologyChanged) { "angle-only changes refresh accessibility geometry" }
        val target = hit(23f, 17f)
        check(target == 2 && hit(7f) == 0)
        check(ExactCanvasView.shouldFirePressOnUp(false, target, child.generation, scene, 23f, 17f, 23f, 17f, 2f))
        check(!ExactCanvasView.shouldFirePressOnUp(false, target, child.generation, scene, 23f, 17f, 30f, 17f, 2f))
        check(!child.canCull(scene, scene.transforms.visual(child.id, sample)))
        requireThrows("truncated translation") { translate(0f, 0f, count = 2) }
        requireThrows("truncated rotation") { translate(0f, 0f, -90f, count = 2) }
        requireThrows("nonfinite rotation") { translate(0f, 0f, Float.NaN) }
        check(hit(23f, 17f) == 2)
        translate(0f, 0f)
        check(hit(23f, 17f) == 0 && hit(7f) == 2)
    }

    private fun testCanvasMotion() {
        val scene = SceneState()
        fun node(id: Int, w: Float, h: Float, parent: Int = 0) = SceneNode(id).apply {
            generation = 1
            width = w
            height = h
            parentId = parent
            scene.nodes[id] = this
        }
        val clip = node(1, 280f, 140f)
        val photo = node(2, 230f, 110f, 1)
        val handle = node(3, 170f, 75f, 2)
        clip.children = intArrayOf(2)
        photo.children = intArrayOf(3)
        fun apply(id: Int, kind: Int = 0, depth: Int = 0, touch: Int = 0, scale: Float = 1f,
                  bezier: List<Float>? = null) {
            val buf = ByteBuffer.allocate(160).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(1).putInt(1).put(0.toByte()).put(ByteArray(16))
            buf.putInt(0x4e544f4d).putInt(1)
            buf.putInt(id).putInt(kind).putInt(depth).putInt(touch)
            buf.putFloat(0f).putFloat(0f).putFloat(scale)
            if (bezier == null) buf.put(ByteArray(28)) else {
                buf.putInt(1).putInt(6).putFloat(1f).putFloat(0f)
                for (value in bezier) buf.putFloat(value)
            }
            repeat(4) { buf.putInt(0) }
            scene.applyDelta(buf.array().copyOf(buf.position()))
        }
        requireThrows("negative depth") { apply(3, 12, -1) }
        requireThrows("bad pan") { apply(3, touch = 7) }
        requireThrows("bad scale") { apply(3, scale = Float.NaN) }
        apply(3, bezier = listOf(0.25f, -1f, 0.75f, 2f))
        check(handle.motion?.timing?.curve == 6)
        requireThrows("cubic x out of range") { apply(3, bezier = listOf(-1f, 0f, 1f, 0f)) }
        requireThrows("nonfinite cubic y") { apply(3, bezier = listOf(0f, 0f, 1f, Float.NaN)) }
        apply(3, 24, 1)
        val route = checkNotNull(scene.motionBinding(handle, 0))
        check(route.target == photo.id)
        check(scene.geometry(route) == PhotoSize(280f, 140f, 230f, 110f))
        photo.generation++
        check(route != scene.motionBinding(handle, 0))
        check(scene.motionBinding(handle, photo.id) == null)
        apply(3, 12, 1)
        check(handle.hasGesture)
        apply(3)
        check(!handle.hasGesture)

        clip.flags = FLAG_SCROLLS
        photo.flags = FLAG_SCROLLS
        clip.contentHeight = 240f
        photo.contentWidth = 330f
        fun hit() = hitTestScene(scene, clip.id, { null }, 12f, 12f)
        apply(3, touch = 1)
        val blocked = hit()
        check(blocked.scrollChain().isEmpty())
        apply(3, touch = 2)
        apply(1, touch = 3)
        val horizontal = hit()
        check(horizontal.scrollChain().contentEquals(intArrayOf(2)))
        check(blocked.scrollChain().isEmpty())
        apply(3, touch = 3)
        val vertical = hit()
        check(vertical.scrollChain().contentEquals(intArrayOf(1)))
        check(horizontal.scrollChain().contentEquals(intArrayOf(2)))
        check(vertical.choose(scene, 20f, 60f).nodeId == clip.id)
        check(vertical.choose(scene, 60f, 20f).nodeId == 0)
        clip.generation++
        check(vertical.choose(scene, 20f, 60f).nodeId == 0)
        handle.inert = true
        check(hit().scrollChain().contentEquals(intArrayOf(2, 1)))

        // A scaled child can outgrow an unclipped ancestor and still receive input.
        clip.flags = 0
        photo.flags = FLAG_PRESSABLE
        clip.width = photo.width
        apply(2, scale = 1.25f)
        val sample = GestureController.TransformState().apply { scale = 1.25f }
        fun outer() = hitTestScene(scene, clip.id, { if (it == 2) sample else null }, 246f, 10f)
        check(outer().pressableId == 2)
        clip.clipEnabled = true
        check(outer().pressableId == 0)

        clip.clipEnabled = false
        photo.layoutSample = doubleArrayOf(20.0, 5.0, 40.0, 20.0)
        fun shownHit(x: Float) = hitTestScene(scene, clip.id, { null }, x, 12f).pressableId
        check(shownHit(30f) == photo.id && shownHit(90f) == 0)
        check(photo.x == 0f && photo.width == 230f)
        val timed = CanvasTiming(4, 1f, 0f, 0f, 0f, 0f, 0f)
        val updates = ArrayList<CanvasTiming?>()
        timed.updateLayout(true, false, true, updates::add)
        timed.updateLayout(false, true, true, updates::add)
        timed.copy(duration = 0f).updateLayout(false, true, true, updates::add)
        timed.updateLayout(false, true, false, updates::add)
        timed.updateLayout(false, false, false, updates::add)
        check(updates == listOf(timed, null, null))
        photo.layoutSample = null
        check(shownHit(90f) == photo.id)
    }

    private fun testReparentedGesture() {
        val scene = SceneState()
        fun publish(parent: Int, generation: Int, declareGesture: Boolean = false): Boolean {
            val version = scene.gesturesVersion
            val buf = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(1).putInt(1).put(0.toByte()).put(ByteArray(12)) // incremental, no root or ID lists
            buf.putInt(1).putInt(3).put(MASK_GEOM.toByte())
            buf.putInt(generation).putShort(0).putInt(0).putInt(parent).put(ByteArray(17))
            if (declareGesture) {
                buf.putInt(1).putInt(3).putInt(1).put(65.toByte())
                repeat(3) { buf.putInt(0) } // removed gestures, styles, reorders
            } else {
                repeat(4) { buf.putInt(0) } // gestures, removed gestures, styles, reorders
            }
            scene.applyDelta(buf.array().copyOf(buf.position()))
            check(scene.gestureAncestors == setOf(parent))
            return scene.gesturesVersion != version
        }
        check(publish(1, 1, declareGesture = true))
        check(!publish(2, 1))
        check(publish(2, 2))
        check(!publish(2, 2))
    }

    private fun testFontStackGenericBeforeBundledDoesNotInvert() {
        val bundled = mapOf("CustomFallback" to "app_assets/fonts/CustomFallback.ttf")
        // Generic family ahead of bundled font must stop at generic (returning null), matching resolveStackTypeface.
        val genericFirst = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("sans-serif", "CustomFallback"),
            lookupAsset = { bundled[it] },
            isInstalled = { false },
        )
        requireHybridEquals(null, genericFirst, "generic-first stack must not skip to bundled fallback")

        // Bundled font ahead of generic selects the bundled asset.
        val bundledFirst = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("CustomFallback", "sans-serif"),
            lookupAsset = { bundled[it] },
            isInstalled = { false },
        )
        requireHybridEquals("app_assets/fonts/CustomFallback.ttf", bundledFirst, "bundled-first stack resolves asset")

        // Installed system font ahead of bundled font stops at installed system font.
        val installedFirst = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("Roboto", "CustomFallback"),
            lookupAsset = { bundled[it] },
            isInstalled = { it == "Roboto" },
        )
        requireHybridEquals(null, installedFirst, "installed system font stops before bundled fallback")

        // Missing unknown family falls through to bundled fallback.
        val missingThenBundled = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("MissingFont", "CustomFallback", "sans-serif"),
            lookupAsset = { bundled[it] },
            isInstalled = { false },
        )
        requireHybridEquals("app_assets/fonts/CustomFallback.ttf", missingThenBundled, "missing family falls through to bundled")
    }

    private fun testImageFlightCancelBeforeHandleInstallAndLateDemandHandshake() {
        val url = "https://cdn.example/photo.png"
        val k1 = ImageCacheKey(url, 64, 64, 0)
        val k2 = ImageCacheKey(url, 256, 256, 0)

        // 1. Flight cancelled while disk lookup was in progress: installing a newly created handle
        //    must immediately cancel that handle and return false (no leaked uncancelled fetch).
        val flightCancelled = ImageStore.Flight(url)
        flightCancelled.addDemand(k1, HTTP_PRIORITY_NORMAL)
        requireHybridEquals(null, flightCancelled.cancel(), "no handle installed yet on early cancel")
        val handleCancels = AtomicInteger(0)
        val lateHandle = object : HttpCallHandle {
            override fun cancel() {
                handleCancels.incrementAndGet()
            }
        }
        requireHybridEquals(
            false,
            flightCancelled.installHandle(lateHandle),
            "installHandle must refuse cancelled flight",
        )
        requireHybridEquals(1, handleCancels.get(), "cancelled flight must immediately cancel newly installed handle")

        // 2. Active flight drains K1, accepts K2 arriving during K1 decode, then marks completed
        //    so any K3 arriving after completion is rejected (forcing caller to spawn a fresh flight).
        val flight = ImageStore.Flight(url)
        requireHybridTrue(flight.addDemand(k1, HTTP_PRIORITY_NORMAL)) { "add k1" }
        val processed = HashSet<ImageCacheKey>()
        val first = flight.nextUnprocessedOrComplete(processed)
        requireHybridEquals(k1, first, "drains k1 first")
        processed.add(k1)

        // K2 arrives before flight finishes draining.
        requireHybridTrue(flight.addDemand(k2, HTTP_PRIORITY_HIGH)) { "add k2 while still draining" }
        val second = flight.nextUnprocessedOrComplete(processed)
        requireHybridEquals(k2, second, "drains late-arriving k2 before completion")
        processed.add(k2)

        // Now all demands are drained -> flight transitions atomically to completed.
        requireHybridEquals(null, flight.nextUnprocessedOrComplete(processed), "completes once drained")
        val k3 = ImageCacheKey(url, 512, 512, 0)
        requireHybridEquals(false, flight.addDemand(k3, HTTP_PRIORITY_HIGH), "completed flight rejects k3 so caller starts new flight")

        // 3. Local decode failure status 422 must NOT be permanent session-long suppression.
        val backoff422 = ImageStore.nextHttpFailureBackoff(null, 422, nowMs = 1_000L)
        requireHybridEquals(false, backoff422.permanent, "422 decode failure must not permanently suppress retries")
        val backoff404 = ImageStore.nextHttpFailureBackoff(null, 404, nowMs = 1_000L)
        requireHybridEquals(true, backoff404.permanent, "404 remains permanent")
    }

    private fun testWorldHostDistinguishesUnattachedFromClosed() {
        // Before attach(), postMessage("world", ...) must return POST_FULL (queued for retry),
        // NEVER POST_CLOSED (which would drop initial boot messages permanently).
        val host = ExactWorldHost()
        requireHybridEquals(
            ExactWorldHost.POST_FULL,
            host.postMessage("world", "boot-ping"),
            "unattached ExactWorldHost queues world posts via POST_FULL",
        )
        requireHybridEquals(
            ExactWorldHost.POST_ACCEPTED,
            host.postMessage("other", "ignored"),
            "non-world target accepted without blocking",
        )

        // Pure state-machine checks across all lifecycle states.
        requireHybridEquals(
            ExactWorldHost.POST_FULL,
            ExactWorldHost.resolvePostStatus("world", ExactWorldHost.STATE_UNATTACHED, null),
            "STATE_UNATTACHED returns POST_FULL",
        )
        var forwarded = 0
        requireHybridEquals(
            ExactWorldHost.POST_ACCEPTED,
            ExactWorldHost.resolvePostStatus("world", ExactWorldHost.STATE_ATTACHED) {
                forwarded++
                ExactWorldHost.POST_ACCEPTED
            },
            "STATE_ATTACHED forwards to surface",
        )
        requireHybridEquals(1, forwarded, "attached surface postMessage invoked once")
        requireHybridEquals(
            ExactWorldHost.POST_CLOSED,
            ExactWorldHost.resolvePostStatus("world", ExactWorldHost.STATE_CLOSED) {
                throw AssertionError("closed host must not call surface")
            },
            "STATE_CLOSED returns POST_CLOSED without calling surface",
        )

        // After onDestroy(), host transitions to permanently closed and returns POST_CLOSED.
        host.onDestroy()
        requireHybridEquals(
            ExactWorldHost.POST_CLOSED,
            host.postMessage("world", "late-ping"),
            "destroyed ExactWorldHost returns POST_CLOSED",
        )
    }

    private fun testBidiUtf16SelectionPreservation() {
        val bidi = "مرحبا Exact 42 שלום"
        // Mid-string selection across RTL/LTR boundary stays preserved across engine updates.
        requireHybridEquals(
            6 to 11,
            ExactFieldHost.resolvePreservedSelection(bidi.length, 6, 11, "مرحبا Exact 99 שלום"),
            "mid-string BiDi range selection preserved",
        )
        // Caret parked at end of old text follows the end of newly pushed engine text.
        requireHybridEquals(
            12 to 12,
            ExactFieldHost.resolvePreservedSelection("hello".length, 5, 5, "server-reset"),
            "end-of-field caret tracks new end",
        )
        // Clamping into the middle of a UTF-16 surrogate pair snaps safely to the leading boundary.
        val withEmoji = "مرحبا \uD83D\uDE80 abc"
        requireHybridEquals(
            6,
            ExactFieldHost.clampSelectionUtf16(withEmoji, 7),
            "surrogate pair split avoided",
        )
        requireHybridEquals(
            8,
            ExactFieldHost.clampSelectionUtf16(withEmoji, 8),
            "post-surrogate code point boundary preserved",
        )
    }

    private fun testTextareaViewport() {
        val scene = SceneState()
        val area = SceneNode(1).apply {
            kind = KIND_FIELD
            flags = FLAG_FIELD_MULTILINE
        }
        scene.nodes[1] = area
        fun update(tag: Int, traits: Int = 7) {
            val buf = ByteBuffer.allocate(96).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(1L).putInt(1).put(0.toByte())
            buf.putInt(1).putInt(1).putInt(0).putInt(0)
            buf.putInt(1).putInt(1).put(MASK_META_STR.toByte())
            repeat(4) { buf.putInt(0) }
            buf.put(tag.toByte()).putInt(traits).putInt(0)
            if (tag == 3) buf.putFloat(3f).putFloat(7f).putFloat(5f).putFloat(19f)
            repeat(4) { buf.putInt(0) }
            scene.applyDelta(buf.bytes())
        }
        val growing = 7 or (1 shl 19)
        update(3, growing)
        check(area.growsWithContent)
        val field = checkNotNull(area.fieldHints)
        check(field.top == 3f && field.right == 7f && field.bottom == 5f && field.left == 19f)
        update(1)
        check(!area.growsWithContent)
        val plain = checkNotNull(area.fieldHints)
        check(plain.traits == 7 && plain.top == 0f && plain.bottom == 0f && plain.left == 0f && plain.right == 0f)
        update(1, growing)
        check(area.growsWithContent)
        area.flags = 0
        check(!area.growsWithContent)

        // At 450 dpi the 47 px row leaves no room for TextView's 11 px scroll margin.
        for (top in listOf(94, 0, 47)) {
            val nativeScroll = minOf(top + 11, 94)
            requireHybridEquals(top, ExactFieldHost.caretScrollY(nativeScroll, 47, top, top + 47), "active row at $top")
        }
        requireHybridEquals(10, ExactFieldHost.caretScrollY(10, 120, 47, 94), "visible row stays put")
        requireHybridEquals(47, ExactFieldHost.caretScrollY(5, 94, 94, 141), "reveal the bottom edge")
        requireHybridEquals(5, ExactFieldHost.caretScrollY(5, 20, 0, 47), "native scroll for an oversized line")
    }

    private fun testFieldBackgroundAndAutofocus() {
        fun fieldDelta(
            revision: Long,
            whole: Boolean,
            includeGeom: Boolean,
            flags: Int,
            bgColor: Int,
            generation: Int = 1,
            geometry: Int = 0,
        ): ByteArray {
            val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(revision)
            buf.putInt(1) // scene generation
            buf.put(if (whole) 1.toByte() else 0.toByte())
            buf.putInt(1); buf.putInt(10) // roots = [10]
            buf.putInt(0) // removed
            buf.putInt(0) // renewed
            buf.putInt(1) // 1 node
            buf.putInt(10) // id
            val mask = (if (includeGeom) MASK_GEOM else 0) or MASK_PAINT
            buf.put(mask.toByte())
            if (includeGeom) {
                buf.putInt(generation)
                buf.put(KIND_FIELD.toByte())
                buf.put(ROLE_TEXTBOX.toByte())
                buf.putInt(flags)
                buf.putInt(0) // parent
                buf.putFloat(0f); buf.putFloat(0f); buf.putFloat(200f); buf.putFloat(44f)
                buf.put(geometry.toByte())
            }
            // MASK_PAINT
            buf.putInt(bgColor)
            repeat(4) { buf.putFloat(0f) } // border widths
            repeat(4) { buf.putInt(0) } // border colours
            repeat(4) { buf.putFloat(0f) } // corner radii
            repeat(4) { buf.putInt(0) } // gestures, removed gestures, styles, reorders
            return buf.bytes()
        }

        val scene = SceneState()

        // 1. Plain default <input> (no FLAG_FIELD_BARE) keeps default light/dark surface fill.
        scene.applyDelta(fieldDelta(1L, whole = true, includeGeom = true, flags = FLAG_EDITABLE, bgColor = 0))
        val plain = scene.nodes[10]!!
        requireHybridEquals(false, plain.isFieldBare, "plain input must not be bare")
        requireHybridEquals(
            0xFFF1F5F9.toInt(),
            ExactFieldHost.resolveFieldBackground(plain, darkMode = false),
            "plain input light fallback fill",
        )
        requireHybridEquals(
            0xFF1E293B.toInt(),
            ExactFieldHost.resolveFieldBackground(plain, darkMode = true),
            "plain input dark fallback fill",
        )

        // 2. Explicit transparent, rgba(255,255,255,0), appearance="none", and bare <textarea> stay alpha 0.
        scene.applyDelta(
            fieldDelta(2L, whole = true, includeGeom = true, flags = FLAG_EDITABLE or FLAG_FIELD_BARE, bgColor = 0),
        )
        val bare = scene.nodes[10]!!
        requireHybridEquals(true, bare.isFieldBare, "bare input carries FLAG_FIELD_BARE")
        requireHybridEquals(
            0,
            ExactFieldHost.resolveFieldBackground(bare, darkMode = false),
            "transparent bare input light fill must be Color.TRANSPARENT",
        )
        requireHybridEquals(
            0,
            ExactFieldHost.resolveFieldBackground(bare, darkMode = true),
            "transparent bare input dark fill must be Color.TRANSPARENT",
        )

        // Zero-alpha non-zero RGB (rgba(255,255,255,0) with border) still resolves to Color.TRANSPARENT.
        scene.applyDelta(
            fieldDelta(3L, whole = false, includeGeom = false, flags = 0, bgColor = 0x00FFFFFF),
        )
        requireHybridEquals(
            0,
            ExactFieldHost.resolveFieldBackground(scene.nodes[10]!!, darkMode = false),
            "rgba(255,255,255,0) bare input resolves to alpha 0",
        )

        // Bare multiline <textarea> preserves both FLAG_FIELD_MULTILINE and FLAG_FIELD_BARE.
        scene.applyDelta(
            fieldDelta(
                4L,
                whole = true,
                includeGeom = true,
                flags = FLAG_EDITABLE or FLAG_FIELD_MULTILINE or FLAG_FIELD_BARE,
                bgColor = 0,
            ),
        )
        val bareArea = scene.nodes[10]!!
        requireHybridEquals(true, bareArea.isFieldMultiline && bareArea.isFieldBare, "bare textarea flags")
        requireHybridEquals(
            0,
            ExactFieldHost.resolveFieldBackground(bareArea, darkMode = false),
            "bare transparent textarea resolves to Color.TRANSPARENT",
        )

        // 3. light-dark(transparent, #1e293b): alpha 0 in light mode, #1e293b in dark mode.
        scene.applyDelta(fieldDelta(5L, whole = false, includeGeom = false, flags = 0, bgColor = 0))
        requireHybridEquals(
            0,
            ExactFieldHost.resolveFieldBackground(scene.nodes[10]!!, darkMode = false),
            "light-dark(transparent, #1e293b) in light mode",
        )
        scene.applyDelta(
            fieldDelta(6L, whole = false, includeGeom = false, flags = 0, bgColor = 0xFF1E293B.toInt()),
        )
        requireHybridEquals(
            0xFF1E293B.toInt(),
            ExactFieldHost.resolveFieldBackground(scene.nodes[10]!!, darkMode = true),
            "light-dark(transparent, #1e293b) in dark mode",
        )

        // 4. Dynamic incremental MASK_PAINT-only transitions #e0f2fe -> transparent -> #e0f2fe.
        scene.applyDelta(
            fieldDelta(7L, whole = false, includeGeom = false, flags = 0, bgColor = 0xFFE0F2FE.toInt()),
        )
        requireHybridEquals(
            0xFFE0F2FE.toInt(),
            ExactFieldHost.resolveFieldBackground(scene.nodes[10]!!, darkMode = false),
            "dynamic solid fill #e0f2fe",
        )
        scene.applyDelta(fieldDelta(8L, whole = false, includeGeom = false, flags = 0, bgColor = 0))
        requireHybridEquals(true, scene.nodes[10]!!.isFieldBare, "MASK_PAINT delta preserves FLAG_FIELD_BARE")
        requireHybridEquals(
            0,
            ExactFieldHost.resolveFieldBackground(scene.nodes[10]!!, darkMode = false),
            "dynamic transition to transparent",
        )
        scene.applyDelta(
            fieldDelta(9L, whole = false, includeGeom = false, flags = 0, bgColor = 0xFFE0F2FE.toInt()),
        )
        requireHybridEquals(
            0xFFE0F2FE.toInt(),
            ExactFieldHost.resolveFieldBackground(scene.nodes[10]!!, darkMode = false),
            "dynamic transition back to #e0f2fe",
        )

        fun mount(generation: Int, flags: Int = 0, whole: Boolean = false, geometry: Int = 16): Int? {
            scene.applyDelta(fieldDelta(scene.revision + 1, whole, true, FLAG_EDITABLE or flags, 0, generation, geometry))
            return scene.takeAutofocus(scene.editableIds)
        }
        requireHybridEquals(null, mount(1), "adding autofocus to a mounted field")
        requireHybridEquals(10, mount(2), "autofocus on a new generation")
        requireHybridEquals(null, scene.takeAutofocus(scene.editableIds), "second layout of the same field")
        requireHybridEquals(null, mount(2), "same-generation geometry")
        requireHybridEquals(null, mount(2, whole = true), "theme refresh")
        requireHybridEquals(null, mount(3, FLAG_DISABLED), "disabled field")
        requireHybridEquals(null, mount(3), "enabling does not remount")
        requireHybridEquals(null, mount(4, FLAG_FIELD_READONLY), "read-only field")
        requireHybridEquals(null, mount(5, FLAG_AX_HIDDEN), "hidden field")
        requireHybridEquals(null, mount(6, FLAG_AX_CHECKED, geometry = 0), "checked is independent of autofocus")
        requireHybridEquals(10, mount(7, whole = true), "new generation in a full scene")
    }

    private fun testScrollReportAxis() {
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
            // Both axes have travel, but the action receives just the authored axis.
            buf.putFloat(720f).putFloat(600f).putFloat(Float.POSITIVE_INFINITY).putFloat(Float.NEGATIVE_INFINITY)
            repeat(4) { buf.putInt(0) }
            scene.applyDelta(buf.bytes())
            return checkNotNull(scene.nodes[1])
        }
        val rail = publish(1, 2)
        check(!rail.inert && rail.canScrollX && rail.canScrollY)
        check(!rail.moveScroll(0f, 20f))
        for (x in listOf(240f, 479.75f, 480f, 0f)) {
            check(rail.moveScroll(x, 20f))
            requireHybridEquals(x, rail.reportOffset, "horizontal scroll reports the displayed left offset")
            check(!rail.moveScroll(x, 20f))
        }
        val column = publish(2, 0)
        check(!column.moveScroll(50f, column.scrollY))
        check(column.moveScroll(50f, 64f))
        requireHybridEquals(64f, column.reportOffset, "vertical scroll ignores horizontal travel")
        val viewport = publish(3, 8, top = 160f)
        check(viewport.scrollY == 160f && viewport.scrollX == 50f)
        viewport.moveScroll(30f, 0f)
        val restored = publish(4, 8, top = 160f, whole = true)
        check(restored.scrollX == 30f && restored.scrollY == 0f)
        restored.moveScroll(40f, 80f)
        val both = publish(5, 12, left = 999f, top = 160f)
        check(both.scrollX == 480f && both.scrollY == 80f)
        check(scene.wroteScroll(1, true) && !scene.wroteScroll(1, false))
        check(publish(6, 0).scrollY == 80f)
        check(publish(7, 8, top = 160f).scrollY == 160f)
        check(publish(8, 8, top = 0f).scrollY == 0f)
        check(publish(9, 8, top = 999f).scrollY == 480f)
        scene.nodes[1]!!.moveScroll(40f, 30f)
        check(publish(10, 8, top = 999f, generation = 2).scrollY == 480f)
        val horizontal = publish(11, 6, left = 12.5f, generation = 2)
        check(horizontal.scrollY == 480f && horizontal.reportOffset == 12.5f)
        horizontal.moveScroll(100f, 50f)
        check(publish(12, 6, left = 12.5f, generation = 2).scrollX == 100f)
        check(!scene.wroteScroll(1, true))
        scene.resetOnDecodeFailure()
        check(publish(13, 6, left = 12.5f, generation = 2, whole = true).scrollX == 12.5f)
        val inert = publish(14, 3)
        check(inert.inert && inert.reportsScrollX)
        inert.reset(2)
        check(!inert.inert && !inert.reportsScrollX)
    }

    private fun testQuietScrollWakeSuppression() {
        val negInf = Float.NEGATIVE_INFINITY
        val posInf = Float.POSITIVE_INFINITY
        requireHybridEquals(true, ExactCanvasView.isUnboundedQuiet(negInf, posInf), "unbounded quiet interval recognized")
        requireHybridEquals(false, ExactCanvasView.isUnboundedQuiet(negInf, 400f), "finite upper bound is bounded")
        requireHybridEquals(false, ExactCanvasView.isUnboundedQuiet(posInf, negInf), "empty interval is not quiet")

        // Unbounded quiet scroller must never wake during drag or on settle.
        requireHybridEquals(false, ExactCanvasView.shouldWakeForScroll(120f, negInf, posInf, force = false), "unbounded quiet skips drag wake")
        requireHybridEquals(false, ExactCanvasView.shouldWakeForScroll(120f, negInf, posInf, force = true), "unbounded quiet skips settle wake")

        // Finite virtualized quiet window suppresses mid-drag wakes inside [lo, hi], wakes outside or on settle.
        requireHybridEquals(false, ExactCanvasView.shouldWakeForScroll(180f, 50f, 350f, force = false), "inside finite quiet skips drag wake")
        requireHybridEquals(true, ExactCanvasView.shouldWakeForScroll(380f, 50f, 350f, force = false), "crossing upper bound wakes immediately")
        requireHybridEquals(true, ExactCanvasView.shouldWakeForScroll(20f, 50f, 350f, force = false), "crossing lower bound wakes immediately")
        requireHybridEquals(true, ExactCanvasView.shouldWakeForScroll(180f, 50f, 350f, force = true), "settle on finite virtualized window reports once")

        // Unknown/empty interval (+Inf, -Inf) wakes normally.
        requireHybridEquals(true, ExactCanvasView.shouldWakeForScroll(10f, posInf, negInf, force = false), "unknown interval wakes")
    }

    private fun testFocusScopeAndCoverDetection() {
        val scene = SceneState()
        val root = SceneNode(1)
        val homeEntry = SceneNode(2).apply {
            parentId = 1
            flags = FLAG_COVERED
            inert = true
        }
        val homeField = SceneNode(3).apply { parentId = 2 }
        val unroutedField = SceneNode(4).apply { parentId = 1 }
        scene.nodes[1] = root
        scene.nodes[2] = homeEntry
        scene.nodes[3] = homeField
        scene.nodes[4] = unroutedField
        val entry = SceneEntry(
            visit = 42L,
            nodeId = 2,
            outlet = 1,
            colX = 0f,
            colW = 0f,
            order = 0,
            modalGroup = 0,
            column = 0,
            presentation = 0,
            selected = true,
            backGuarded = false,
            isPlaceholder = false,
        )
        scene.entries.add(entry)
        scene.entryByNode[2] = entry

        requireHybridEquals(42L, scene.enclosingEntryVisit(3), "routed field resolves enclosing visit")
        requireHybridEquals(0L, scene.enclosingEntryVisit(4), "unrouted field resolves root scope 0")
        requireHybridEquals(true, scene.hasEntryVisit(42L), "present visit reported live")
        requireHybridEquals(false, scene.hasEntryVisit(99L), "popped visit reported absent")
        requireHybridEquals(true, scene.isHiddenByCoverOrInert(3), "descendant of covered route is hidden")
        requireHybridEquals(false, scene.isHiddenByCoverOrInert(4), "uncovered unrouted field is visible")
        unroutedField.inert = true
        requireHybridEquals(true, scene.isHiddenByCoverOrInert(4), "inert unrouted field is hidden")
    }

    private fun testWholeDeltaPreservesScrollAcrossSameGenAndDropsOnRenewal() {
        fun singleScrollNodeDelta(
            revision: Long,
            nodeGen: Int,
            renewed: Boolean,
            textColor: Int,
            hasTextColor: Boolean,
        ): ByteArray {
            val buf = ByteBuffer.allocate(512).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(revision)
            buf.putInt(1) // scene generation
            buf.put(1.toByte()) // whole = true
            buf.putInt(1); buf.putInt(7) // roots = [7]
            buf.putInt(0) // removed
            if (renewed) { buf.putInt(1); buf.putInt(7) } else { buf.putInt(0) } // renewed
            buf.putInt(1) // 1 node
            buf.putInt(7) // id
            buf.put((MASK_GEOM or MASK_TEXT_STYLE or MASK_SCROLL).toByte())
            // MASK_GEOM
            buf.putInt(nodeGen)
            buf.put(KIND_BOX.toByte())
            buf.put(0.toByte()) // role
            buf.putInt(FLAG_SCROLLS)
            buf.putInt(0) // parent
            buf.putFloat(0f); buf.putFloat(0f); buf.putFloat(300f); buf.putFloat(600f)
            buf.put(0.toByte()) // inert
            // MASK_TEXT_STYLE
            buf.putInt(textColor)
            buf.putFloat(16f)
            buf.putShort(400.toShort())
            buf.putFloat(0f)
            buf.put(0.toByte())
            buf.put((if (hasTextColor) 28 else 12).toByte())
            buf.putFloat(1f)
            buf.put(0.toByte())
            buf.putShort(0.toShort())
            // MASK_SCROLL
            buf.putFloat(500f); buf.putFloat(1200f)
            buf.putFloat(Float.POSITIVE_INFINITY); buf.putFloat(Float.POSITIVE_INFINITY)
            // gestures, removed gestures, styles, reorders
            repeat(4) { buf.putInt(0) }
            return buf.bytes()
        }

        val scene = SceneState()
        scene.applyDelta(singleScrollNodeDelta(1L, nodeGen = 3, renewed = false, textColor = 0, hasTextColor = true))
        val first = scene.nodes[7]!!
        requireHybridTrue(first.hasTextColor) { "transparent black must preserve hasTextColor=true" }
        requireHybridEquals(3, (first.textFlags shr 2) and 3, "colour presence preserves underline and strike")
        requireHybridEquals(0, first.textColor, "transparent black ARGB")
        first.scrollX = 12f
        first.scrollY = 240f

        // Same generation, non-renewed whole refresh (e.g. live theme/palette change) preserves scroll.
        scene.applyDelta(singleScrollNodeDelta(2L, nodeGen = 3, renewed = false, textColor = 0, hasTextColor = false))
        val refreshed = scene.nodes[7]!!
        requireHybridEquals(12f, refreshed.scrollX, "whole theme refresh preserves scrollX")
        requireHybridEquals(240f, refreshed.scrollY, "whole theme refresh preserves scrollY")
        requireHybridTrue(!refreshed.hasTextColor) { "omitted colour clears hasTextColor" }

        // Renewed node ID drops saved scroll even when generation matches.
        scene.applyDelta(singleScrollNodeDelta(3L, nodeGen = 3, renewed = true, textColor = 0, hasTextColor = false))
        val renewedNode = scene.nodes[7]!!
        requireHybridEquals(0f, renewedNode.scrollX, "renewed node drops saved scrollX")
        requireHybridEquals(0f, renewedNode.scrollY, "renewed node drops saved scrollY")

        // New generation also drops saved scroll.
        renewedNode.scrollY = 180f
        scene.applyDelta(singleScrollNodeDelta(4L, nodeGen = 4, renewed = false, textColor = 0, hasTextColor = false))
        val nextGen = scene.nodes[7]!!
        requireHybridEquals(0f, nextGen.scrollY, "generation bump drops saved scrollY")
    }

    private fun testShortLineHeightBaselineMetrics() {
        fun requireClose(expected: Float, actual: Float, label: String) {
            val diff = kotlin.math.abs(expected - actual)
            requireHybridTrue(actual.isFinite() && diff <= 1e-4f) {
                "$label: expected <$expected>, got <$actual>"
            }
        }

        // Core invariant bounds: finite, non-negative, +0.0f on zero/negative/non-finite inputs, <= height.
        requireHybridEquals(0, clampBaseline(Float.NaN, 10f).toRawBits(), "NaN baseline clamps to +0")
        requireHybridEquals(0, clampBaseline(10f, Float.NaN).toRawBits(), "NaN height clamps to +0")
        requireHybridEquals(0, clampBaseline(Float.POSITIVE_INFINITY, 10f).toRawBits(), "+Inf baseline clamps to +0")
        requireHybridEquals(0, clampBaseline(10f, Float.POSITIVE_INFINITY).toRawBits(), "+Inf height clamps to +0")
        requireHybridEquals(0, clampBaseline(12f, -1f).toRawBits(), "negative height clamps to +0")
        requireHybridEquals(0, clampBaseline(12f, 0f).toRawBits(), "zero height clamps to +0")
        requireHybridEquals(0, clampBaseline(12f, -0.0f).toRawBits(), "-0 height clamps to +0")
        requireHybridEquals(0, clampBaseline(-0.0f, 10f).toRawBits(), "-0 baseline normalizes to +0")
        requireHybridEquals(0, clampBaseline(-3f, 10f).toRawBits(), "negative baseline clamps to +0")
        requireHybridEquals(9f, clampBaseline(11.13f, 9f), "baseline above height clamps to height")
        requireHybridEquals(8.6f, clampBaseline(8.6f, 9f), "in-bounds baseline preserved")

        // Half-leading shift matches CSS 2.1 for positive, negative, zero, and degenerate inputs.
        val density = 3f
        val ascPx = -33.39f // Roboto 12dp @ 3x (-11.13dp)
        val descPx = 8.79f // Roboto 12dp @ 3x (+2.93dp)
        requireClose(-7.59f, lineLeadingShiftPx(ascPx, descPx, 9f * density), "short line-height negative half-leading")
        requireClose(14.91f, lineLeadingShiftPx(ascPx, descPx, 24f * density), "tall line-height positive half-leading")
        requireHybridEquals(0f, lineLeadingShiftPx(0f, 0f, 9f * density), "zero natural line height gives zero shift")
        requireHybridEquals(0f, lineLeadingShiftPx(ascPx, descPx, 0f), "zero target line height gives zero shift")
        requireHybridEquals(0f, lineLeadingShiftPx(ascPx, descPx, Float.NaN), "NaN target gives zero shift")

        val out = FloatArray(3)
        // Normal single-line (lineHeight == 0): natural height and unshifted ascent.
        singleLineMetrics(24f, ascPx, descPx, 0f, density, out)
        requireHybridEquals(8f, out[0], "normal width")
        requireHybridEquals(15f, out[1], "normal height")
        requireClose(11.13f, out[2], "normal baseline")

        // Tight (font-size=12, line-height=1 -> 12dp) and Short (line-height=9px -> 9dp).
        singleLineMetrics(24f, ascPx, descPx, 12f, density, out)
        requireHybridEquals(12f, out[1], "tight height")
        requireClose(10.10f, out[2], "tight baseline stays inside box")
        requireHybridTrue(out[2] in 0f..out[1]) { "tight invariant" }

        singleLineMetrics(24f, ascPx, descPx, 9f, density, out)
        requireHybridEquals(9f, out[1], "short 9px height")
        requireClose(8.60f, out[2], "short 9px half-leading baseline inside box")
        requireHybridTrue(out[2] in 0f..out[1]) { "short 9px invariant" }

        // Extreme short line-height where half-leading still exceeds box height clamps cleanly to out[1].
        singleLineMetrics(24f, ascPx, descPx, 4f, density, out)
        requireHybridEquals(4f, out[1], "4px height")
        requireHybridEquals(4f, out[2], "4px baseline clamps to box height")

        singleLineMetrics(24f, ascPx, descPx, 0.5f, density, out)
        requireHybridEquals(1f, out[1], "0.5px ceils to 1dp")
        requireHybridEquals(1f, out[2], "0.5px baseline clamps to 1dp")

        // Tall explicit line-height centers baseline with positive half-leading.
        singleLineMetrics(24f, ascPx, descPx, 24f, density, out)
        requireHybridEquals(24f, out[1], "24px height")
        requireClose(16.10f, out[2], "24px baseline centered")

        // Scaled font (e.g. fontScale=2.0 -> 24dp font) with fixed 18px line-height stays valid.
        singleLineMetrics(48f, ascPx * 2f, descPx * 2f, 18f, density, out)
        requireHybridEquals(18f, out[1], "scaled font fixed 18px height")
        requireClose(17.20f, out[2], "scaled font fixed 18px baseline inside box")

        // Float round-trip density (2.8x) must not inflate exact 14dp explicit line-height to 15dp.
        singleLineMetrics(28f, -31.164f, 8.204f, 14f, 2.8f, out)
        requireHybridEquals(14f, out[1], "density round-trip preserves exact 14dp height")
        requireHybridTrue(out[2] in 0f..out[1]) { "density round-trip invariant" }

        // Negative or non-finite lineHeight falls back to natural height without NaN/Inf.
        for (bad in floatArrayOf(-4f, Float.NaN, Float.POSITIVE_INFINITY)) {
            singleLineMetrics(24f, ascPx, descPx, bad, density, out)
            requireHybridEquals(15f, out[1], "invalid lineHeight=$bad falls back to natural height")
            requireClose(11.13f, out[2], "invalid lineHeight=$bad baseline")
        }

        // Multi-line / min-content StaticLayout fallback with short line-height must also satisfy 0 <= baseline <= height.
        multilineMetrics(24f, 43, 1, 34, ascPx, descPx, 9f, styled = false, density = density, out = out)
        requireHybridEquals(9f, out[1], "min-content single line uses explicit 9dp height")
        requireHybridTrue(out[2] in 0f..out[1]) { "min-content 9dp baseline (${out[2]}) must stay within ${out[1]}" }

        multilineMetrics(24f, 55, 2, 34, ascPx, descPx, 4f, styled = false, density = density, out = out)
        requireHybridEquals(8f, out[1], "two lines at 4dp height")
        requireClose((34f - 15.09f) / density, out[2], "two lines at 4dp half-leading baseline")
        requireHybridTrue(out[2] in 0f..out[1]) { "two-line 4dp invariant" }

        multilineMetrics(24f, 46, 2, 34, ascPx, descPx, 1f, styled = false, density = density, out = out)
        requireHybridEquals(2f, out[1], "two lines at 1dp height")
        requireHybridEquals(2f, out[2], "two lines at 1dp baseline clamps to box height")

        // Styled multi-run paragraph retains larger span height without applying strut shift, and still clamps.
        multilineMetrics(90f, 144, 1, 114, ascPx, descPx, 20f, styled = true, density = density, out = out)
        requireHybridEquals(48f, out[1], "styled paragraph retains 48dp span height")
        requireClose(38f, out[2], "styled paragraph keeps unshifted span baseline")

        multilineMetrics(90f, 30, 1, 45, ascPx, descPx, 0f, styled = true, density = density, out = out)
        requireHybridEquals(10f, out[1], "styled degenerate layout height")
        requireHybridEquals(10f, out[2], "styled degenerate baseline still clamps to height")

        multilineMetrics(0f, 0, 0, 0, ascPx, descPx, 9f, styled = false, density = density, out = out)
        requireHybridEquals(0f, out[1], "zero lines height")
        requireHybridEquals(0f, out[2], "zero lines baseline")
    }
}
