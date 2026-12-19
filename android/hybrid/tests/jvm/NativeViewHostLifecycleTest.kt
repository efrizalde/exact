package exact.android

import android.content.Context
import android.graphics.Canvas
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeProvider
import android.widget.FrameLayout
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.StandardCharsets
import java.util.Random

/**
 * End-to-end JVM lifecycle, compositing, touch-handoff, accessibility, scaling, and P13 fail-loud
 * tests exercising real [ExactNativeViewHost], [ExactNativeContainer], [SharedNativeModuleState],
 * and [CanvasAccessibility] instances against the lightweight JVM framework shims.
 */
internal object NativeViewHostLifecycleTest {
    private fun requireTrue(cond: Boolean, msg: () -> String) {
        if (!cond) throw AssertionError(msg())
    }

    private fun requireEquals(expected: Any?, actual: Any?, label: String) {
        if (expected != actual) throw AssertionError("$label: expected <$expected>, got <$actual>")
    }

    private fun SceneNode.setUniformRadius(r: Float) {
        radiusTL = r
        radiusTR = r
        radiusBR = r
        radiusBL = r
    }

    private fun SceneNode.setBounds(x: Float, y: Float, w: Float, h: Float) {
        this.x = x
        this.y = y
        this.width = w
        this.height = h
    }

    private fun SceneNode.setUniformBorder(w: Float, color: Int) {
        borderTop = w
        borderRight = w
        borderBottom = w
        borderLeft = w
        borderColorTop = color
        borderColorRight = color
        borderColorBottom = color
        borderColorLeft = color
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

    private fun encodeExnvTail(
        whole: Boolean,
        removals: IntArray = IntArray(0),
        upserts: List<Triple<Int, String, String>> = emptyList(),
    ): ByteBuffer {
        val buf = ByteBuffer.allocate(2048).order(ByteOrder.LITTLE_ENDIAN)
        buf.putInt(NATIVE_VIEW_TAIL_MAGIC)
        buf.put(if (whole) 1 else 0)
        buf.putInt(removals.size)
        for (r in removals) buf.putInt(r)
        buf.putInt(upserts.size)
        for ((id, tag, props) in upserts) {
            buf.putInt(id)
            val tb = tag.toByteArray(StandardCharsets.UTF_8)
            buf.putInt(tb.size).put(tb)
            val pb = props.toByteArray(StandardCharsets.UTF_8)
            buf.putInt(pb.size).put(pb)
        }
        buf.flip()
        return buf
    }

    private fun syncModuleContext(ctx: Context): ExactModuleContext = ExactModuleContext(
        androidContext = ctx,
        postDelayedHook = { _, _ -> },
        removeCallbacksHook = {},
        scheduleFrameHook = {},
        cancelFrameHook = {},
        postMainHook = { it() },
    )

    private class RecordingChildView(
        context: Context,
        private val markerColor: Int = 0xFF123456.toInt(),
    ) : ViewGroup(context) {
        val touchLog = ArrayList<Int>()
        var consumeDown = true
        var drawCalls = 0
        var customBypassProvider: AccessibilityNodeProvider? = null

        override fun onDraw(canvas: Canvas) {
            drawCalls++
            val p = android.graphics.Paint().apply { color = markerColor }
            canvas.drawRect(-1f, -1f, -1f, -1f, p)
        }

        override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
            touchLog.add(ev.actionMasked)
            return if (ev.actionMasked == MotionEvent.ACTION_DOWN) consumeDown else consumeDown
        }

        override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider? {
            return customBypassProvider ?: super.getAccessibilityNodeProvider()
        }
    }

    private class TestNativeModule(
        context: ExactModuleContext,
        private val onCreateView: (Map<String, String>, ExactNativeEvents) -> RecordingChildView,
    ) : ExactModule(context) {
        var createCount = 0
        var setPropsCount = 0
        var destroyCount = 0
        var moduleDestroyed = false
        var failNextCreate = false
        var failNextSetProps = false
        val instances = LinkedHashMap<Int, TestInstance>()
        var lastEvents: ExactNativeEvents? = null

        inner class TestInstance(
            val id: Int,
            override val view: RecordingChildView,
            events: ExactNativeEvents,
        ) : ExactNativeInstance(events) {
            var lastProps: Map<String, String> = emptyMap()

            override fun setProps(props: Map<String, String>) {
                if (failNextSetProps) {
                    failNextSetProps = false
                    throw IllegalStateException("injected setProps failure")
                }
                setPropsCount++
                lastProps = props
            }

            override fun destroy() {
                destroyCount++
            }
        }

        override val views = mapOf(
            "test-box" to ExactNativeFactory.of<TestNativeModule> { mod, props, events ->
                if (mod.failNextCreate) {
                    mod.failNextCreate = false
                    throw IllegalStateException("injected create failure")
                }
                mod.createCount++
                mod.lastEvents = events
                val v = mod.onCreateView(props, events)
                val inst = mod.TestInstance(mod.createCount, v, events)
                inst.lastProps = props
                mod.instances[mod.createCount] = inst
                inst
            },
        )

        override fun destroy() {
            moduleDestroyed = true
        }
    }

    fun runAll() {
        testPublishSceneLifecycleEagerMountRollbackAndSheetHost()
        testContainerDispatchDrawEarlierSiblingBackdropCutoutsAndBorders()
        testTransparentNativeOverEarlierUnderlaysAndTranslucentSiblingGroups()
        testContainerTouchHandoffClipAndBlocking()
        testDisabledDynamicDescendantAndBypassProviderAccessibility()
        testOrdinaryDisabledHideCleanupInertAndFastExitAccessibility()
        testSvgAccessibleName()
        testCanvasAccessibilityVisibleIndexAndHoverOverflowAndLiftedReorder()
        testZeroHeightWrapperOcclusionScaleZeroAndPlainAppParity()
        testFadingParent500SiblingsLinearBackdropScalingAndFailLoudApi()
        testNestedOpacityPixelBlendingRoundedAxOcclusionViewportClipAndOverflowCull()
    }

    private fun testPublishSceneLifecycleEagerMountRollbackAndSheetHost() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        val am = ctx.getAccessibilityManagerForTest()
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(400, 800) }
        rootLayout.addView(canvasView)
        val scene = SceneState()
        val emitted = ArrayList<String>()
        var moduleRef: TestNativeModule? = null

        val host = ExactNativeViewHost(
            context = ctx,
            packageName = "dev.exact.test",
            rootLayout = rootLayout,
            scene = scene,
            canvasView = canvasView,
            onNativeEvent = { _, id, _, kind, value -> emitted.add("$id:$kind:$value") },
            moduleFactory = { mc ->
                TestNativeModule(mc) { _, _ -> RecordingChildView(ctx) }.also { moduleRef = it }
            },
            moduleContext = syncModuleContext(ctx),
        )
        requireEquals(1, am.listenerCountForTest(), "init registers AccessibilityStateChangeListener")
        requireTrue(canvasView.getOnGenericMotionListenerForTest() != null) { "init installs OnGenericMotionListener" }

        // Publish scene with visible native view (2) and offscreen hidden native view (3, clipped by scroll).
        val err1 = host.publishScene(
            rev = 1L,
            whole = true,
            onCanvasUpdated = {
                scene.revision = 1L
                val root = addNode(scene, 1, w = 200f, h = 200f, flags = FLAG_SCROLLS, children = intArrayOf(2, 3))
                root.contentHeight = 1000f
                addNode(scene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 80f)
                addNode(scene, 3, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 500f, w = 100f, h = 80f)
                scene.roots = intArrayOf(1)
                scene.nativeViewIds = hashSetOf(2, 3)
                scene.nativeViewLayoutSeq++
                scene.nativeViewTopologySeq++
                host.applyTail(
                    encodeExnvTail(
                        whole = true,
                        upserts = listOf(
                            Triple(2, "test-box", "{\"n\":\"vis\"}"),
                            Triple(3, "test-box", "{\"n\":\"off\"}"),
                        ),
                    ),
                    deltaWhole = true,
                )
            },
            onSyncDialogs = {},
        )
        requireEquals(null, err1, "valid publishScene succeeds")
        val mod = requireNotNull(moduleRef)
        requireEquals(2, mod.createCount, "visible and hidden native views eagerly created before ack")
        requireEquals(1, canvasView.hardwareLayerAcquireCount, "hardware layer acquired when visible native view mounts")
        requireEquals(3, rootLayout.childCount, "2 containers + canvasView in rootLayout")
        requireEquals(2, rootLayout.indexOfChild(canvasView), "native viewports mount behind the canvas")
        val containers = List(2) { (rootLayout.getChildAt(it) as NativeViewport).container }
        val offContainer = containers.single { it.visibility == View.GONE }
        val visContainer = containers.single { it !== offContainer }
        requireEquals(View.VISIBLE, visContainer.visibility, "visible container is VISIBLE")
        requireEquals(
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS,
            offContainer.importantForAccessibility,
            "offscreen Step 3 container hides descendants from accessibility",
        )
        requireEquals(false, offContainer.interceptHoverForDisabledProxy, "hidden container does not intercept proxy hover")

        // Verify fail-closed setProps throws out of publishScene and resets scene/retires bindings.
        mod.failNextSetProps = true
        val err2 = host.publishScene(
            rev = 2L,
            whole = false,
            onCanvasUpdated = {
                scene.revision = 2L
                host.applyTail(
                    encodeExnvTail(whole = false, upserts = listOf(Triple(2, "test-box", "{\"n\":\"boom\"}"))),
                    deltaWhole = false,
                )
            },
            onSyncDialogs = {},
        )
        requireTrue(err2 != null) { "throwing setProps fails publishScene closed" }
        requireEquals(2, mod.destroyCount, "failed publishScene resets scene and destroys live instances")
        requireEquals(1, rootLayout.childCount, "reset removes native containers from rootLayout")
        requireEquals(0, canvasView.hardwareLayerAcquireCount, "hardware layer released after reset")

        // Sheet host shares module and cleanly unregisters accessibility listener on destroy.
        val sheetCard = FrameLayout(ctx)
        val sheetCanvas = ExactCanvasView(ctx).apply {
            setSizeForTest(300, 300)
            renderRootOverride = 10
        }
        sheetCard.addView(sheetCanvas)
        val sheetHost = host.createSheetHost(sheetCard, sheetCanvas)
        requireEquals(2, am.listenerCountForTest(), "sheet host registers its own accessibility listener")
        sheetHost.onDestroy()
        requireEquals(1, am.listenerCountForTest(), "sheet host destroy unregisters its accessibility listener")
        requireEquals(false, mod.moduleDestroyed, "sheet host destroy does not destroy shared module")

        host.onDestroy()
        requireEquals(0, am.listenerCountForTest(), "main host destroy unregisters accessibility listener")
        requireEquals(null, canvasView.getOnGenericMotionListenerForTest(), "main host destroy clears generic motion listener")
        requireEquals(true, mod.moduleDestroyed, "main host destroy destroys owned module")
    }

    private fun testContainerDispatchDrawEarlierSiblingBackdropCutoutsAndBorders() {
        val ctx = Context()
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(400, 400) }
        rootLayout.addView(canvasView)
        val scene = SceneState()
        val childViews = ArrayList<RecordingChildView>()

        val host = ExactNativeViewHost(
            context = ctx,
            packageName = "dev.exact.test",
            rootLayout = rootLayout,
            scene = scene,
            canvasView = canvasView,
            onNativeEvent = { _, _, _, _, _ -> },
            moduleFactory = { mc ->
                TestNativeModule(mc) { _, _ -> RecordingChildView(ctx).also { childViews.add(it) } }
            },
            moduleContext = syncModuleContext(ctx),
        )

        // Case A: White root (1) -> [Red earlier Contract sibling (2) at 0..60, Transparent native view (3) at 0..100].
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(2, 3)).bgColor = 0xFFFFFFFF.toInt()
        addNode(scene, 2, parentId = 1, x = 0f, y = 0f, w = 60f, h = 100f).bgColor = 0xFFFF0000.toInt()
        addNode(scene, 3, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        scene.roots = intArrayOf(1)
        scene.nativeViewIds = hashSetOf(3)
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(encodeExnvTail(true, upserts = listOf(Triple(3, "test-box", "{}"))), deltaWhole = true)
        host.sync(failClosed = true)

        val cA = (rootLayout.getChildAt(0) as NativeViewport).container
        val canvasA = Canvas()
        cA.draw(canvasA)
        val whiteIdx = canvasA.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFFFFFFFF.toInt() }
        val redIdx = canvasA.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFFFF0000.toInt() && it.r == 120f }
        val childIdx = canvasA.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFF123456.toInt() }
        requireTrue(whiteIdx >= 0 && redIdx > whiteIdx && childIdx > redIdx) {
            "Case A draws WHITE -> RED earlier sibling [0..120px] -> transparent child view: ${canvasA.ops}"
        }

        // Case B: White root (1) -> 50% group (2) -> [opaque BLUE native view (3) with 2dp GREEN border,
        // deep depth-5 wrapper chain (4->5->6->7->8) with clipped rounded opaque RED later sibling (8)].
        host.resetAll()
        scene.nodes.clear()
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(2)).bgColor = 0xFFFFFFFF.toInt()
        addNode(scene, 2, parentId = 1, w = 200f, h = 200f, opacity = 0.5f, children = intArrayOf(3, 4))
        val nvB = addNode(scene, 3, parentId = 2, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        nvB.bgColor = 0xFF0000FF.toInt()
        nvB.setUniformBorder(2f, 0xFF00FF00.toInt())
        val clipWrap = addNode(scene, 4, parentId = 2, x = 0f, y = 0f, w = 100f, h = 100f, children = intArrayOf(5))
        clipWrap.clipEnabled = true
        clipWrap.clipX = 50f
        clipWrap.clipY = 0f
        clipWrap.clipW = 50f
        clipWrap.clipH = 100f
        addNode(scene, 5, parentId = 4, w = 100f, h = 100f, children = intArrayOf(6))
        addNode(scene, 6, parentId = 5, w = 100f, h = 100f, children = intArrayOf(7))
        addNode(scene, 7, parentId = 6, w = 100f, h = 100f, children = intArrayOf(8))
        val deepSib = addNode(scene, 8, parentId = 7, x = 40f, y = 0f, w = 60f, h = 100f)
        deepSib.bgColor = 0xFFFF0000.toInt()
        deepSib.setUniformRadius(10f)
        scene.roots = intArrayOf(1)
        scene.nativeViewIds = hashSetOf(3)
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(encodeExnvTail(true, upserts = listOf(Triple(3, "test-box", "{}"))), deltaWhole = true)
        host.sync(failClosed = true)

        val cB = (rootLayout.getChildAt(0) as NativeViewport).container
        val canvasB = Canvas()
        cB.draw(canvasB)
        val saveLayerIdx = canvasB.ops.indexOfFirst { it.op == "saveLayerAlpha" && it.alpha in 127..128 }
        val blueIdx = canvasB.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFF0000FF.toInt() }
        val borderIdx = canvasB.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFF00FF00.toInt() && it.isStroke }
        val clipIdx = canvasB.ops.indexOfFirst { it.op == "clipRect" && it.l == 100f && it.r == 200f }
        val clearIdx = canvasB.ops.indexOfFirst { it.isClear && it.color == 0xFF000000.toInt() }
        val restoreIdx = canvasB.ops.indexOfLast { it.op == "restore" }
        requireTrue(
            saveLayerIdx >= 0 &&
                blueIdx > saveLayerIdx &&
                borderIdx > blueIdx &&
                clipIdx > borderIdx &&
                clearIdx > clipIdx &&
                restoreIdx > clearIdx,
        ) {
            "Case B draws saveLayerAlpha(128) -> BLUE -> GREEN stroke border -> clipRect -> opaque CLEAR cutout -> restore: ${canvasB.ops}"
        }
        host.onDestroy()
    }

    private fun testContainerTouchHandoffClipAndBlocking() {
        val ctx = Context()
        val container = ExactNativeContainer(ctx).apply {
            setSizeForTest(200, 200)
            ancestorScrollAxes = { SCROLL_MASK_Y }
        }
        val child = RecordingChildView(ctx)
        container.addView(child)

        // 1. Out-of-clip touch never reaches child.
        container.touchClipRect = android.graphics.Rect(0, 0, 100, 100)
        val outDown = MotionEvent.obtain(10L, 10L, MotionEvent.ACTION_DOWN, 150f, 50f, 0)
        requireEquals(false, container.dispatchTouchEvent(outDown), "out-of-clip touch rejected")
        requireEquals(0, child.touchLog.size, "out-of-clip touch never reaches child")
        container.touchClipRect = null

        // 2. When canvas rejects synthetic ACTION_DOWN during drag, child is NOT cancelled.
        val order1 = ArrayList<String>()
        container.forwardTouchToCanvas = { ev ->
            order1.add("canvas:${ev.actionMasked}")
            false
        }
        val d1 = MotionEvent.obtain(20L, 20L, MotionEvent.ACTION_DOWN, 50f, 50f, 0)
        requireEquals(true, container.dispatchTouchEvent(d1), "child consumes down")
        val m1 = MotionEvent.obtain(20L, 30L, MotionEvent.ACTION_MOVE, 50f, 100f, 0)
        requireEquals(true, container.dispatchTouchEvent(m1), "rejected handoff keeps move on child")
        requireEquals(listOf("canvas:0"), order1, "rejected handoff tried synthetic ACTION_DOWN on canvas")
        requireTrue(!child.touchLog.contains(MotionEvent.ACTION_CANCEL)) {
            "rejected synthetic ACTION_DOWN must NOT cancel child touch stream"
        }
        val u1 = MotionEvent.obtain(20L, 40L, MotionEvent.ACTION_UP, 50f, 100f, 0)
        container.dispatchTouchEvent(u1)

        // 3. When canvas accepts synthetic ACTION_DOWN, canvas receives DOWN BEFORE child receives CANCEL.
        child.touchLog.clear()
        val order2 = ArrayList<String>()
        container.forwardTouchToCanvas = { ev ->
            order2.add("canvas:${ev.actionMasked}")
            true
        }
        val childWithOrder = object : View(ctx) {
            override fun onTouchEvent(ev: MotionEvent): Boolean {
                order2.add("child:${ev.actionMasked}")
                return true
            }
        }
        container.removeAllViews()
        container.addView(childWithOrder)
        val d2 = MotionEvent.obtain(50L, 50L, MotionEvent.ACTION_DOWN, 50f, 50f, 0)
        requireEquals(true, container.dispatchTouchEvent(d2), "down accepted by child")
        val m2 = MotionEvent.obtain(50L, 60L, MotionEvent.ACTION_MOVE, 50f, 100f, 0)
        requireEquals(true, container.dispatchTouchEvent(m2), "accepted handoff moves to canvas")
        requireEquals(
            listOf("child:0", "canvas:0", "child:3", "canvas:2"),
            order2,
            "handoff sends synthetic ACTION_DOWN to canvas BEFORE cancelling child, then forwards MOVE",
        )
        val u2 = MotionEvent.obtain(50L, 70L, MotionEvent.ACTION_UP, 50f, 100f, 0)
        requireEquals(true, container.dispatchTouchEvent(u2), "handed-off ACTION_UP routes to canvas")
        requireEquals("canvas:1", order2.last(), "ACTION_UP delivered to canvas")
    }

    private fun testDisabledDynamicDescendantAndBypassProviderAccessibility() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        val am = ctx.getAccessibilityManagerForTest()
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(400, 400) }
        rootLayout.addView(canvasView)
        val scene = SceneState()
        var mountedGroup: RecordingChildView? = null

        val host = ExactNativeViewHost(
            context = ctx,
            packageName = "dev.exact.test",
            rootLayout = rootLayout,
            scene = scene,
            canvasView = canvasView,
            onNativeEvent = { _, _, _, _, _ -> },
            moduleFactory = { mc ->
                TestNativeModule(mc) { _, _ -> RecordingChildView(ctx).also { mountedGroup = it } }
            },
            moduleContext = syncModuleContext(ctx),
        )

        // Mount disabled native ViewGroup with a custom AccessibilityNodeProvider that bypasses delegate.
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(2))
        val nv = addNode(scene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 80f, flags = FLAG_DISABLED)
        scene.roots = intArrayOf(1)
        scene.nativeViewIds = hashSetOf(2)
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(encodeExnvTail(true, upserts = listOf(Triple(2, "test-box", "{}"))), deltaWhole = true)
        host.sync(failClosed = true)

        val container = (rootLayout.getChildAt(0) as NativeViewport).container
        val group = requireNotNull(mountedGroup)
        val bypassProvider = object : AccessibilityNodeProvider() {}
        group.customBypassProvider = bypassProvider

        // Accessibility OFF: bypass provider is NOT disabled and no ViewTreeObserver listener attached.
        requireEquals(true, group.isEnabled, "bypass view remains enabled while accessibility is OFF")
        requireEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, container.importantForAccessibility, "container is NO while ax OFF")
        requireEquals(0, container.viewTreeObserver.listenerCountForTest(), "no global layout listener while ax OFF")

        // Turn accessibility ON: bypass provider disabled + proxy activated + global layout listener attached.
        am.setEnabledForTest(true)
        requireEquals(false, group.isEnabled, "bypass provider disabled when accessibility turns ON")
        requireEquals(View.IMPORTANT_FOR_ACCESSIBILITY_YES, container.importantForAccessibility, "container proxy activated")
        requireEquals(true, container.interceptHoverForDisabledProxy, "proxy hover interception enabled")
        requireEquals(1, container.viewTreeObserver.listenerCountForTest(), "disabled global layout listener attached")

        // Async clickable child added without a scene delta: addChildrenForAccessibility reconciles it!
        group.customBypassProvider = null
        am.setEnabledForTest(true)
        requireEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, container.importantForAccessibility, "proxy deactivated when no bypass")
        val asyncChild1 = View(ctx).apply { isClickable = true }
        group.addView(asyncChild1)
        container.addChildrenForAccessibility(ArrayList())
        requireTrue(asyncChild1.accessibilityDelegate != null) { "addChildrenForAccessibility wraps newly added descendant" }
        requireEquals(false, asyncChild1.createAccessibilityNodeInfo().isEnabled, "new descendant reports disabled")
        requireEquals(
            false,
            asyncChild1.performAccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null),
            "ACTION_CLICK refused on dynamically added disabled descendant",
        )

        // Second async clickable child reconciled via OnGlobalLayoutListener!
        val asyncChild2 = View(ctx).apply { isClickable = true }
        group.addView(asyncChild2)
        container.viewTreeObserver.dispatchOnGlobalLayout()
        requireEquals(
            false,
            asyncChild2.performAccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null),
            "ACTION_CLICK refused on descendant reconciled via OnGlobalLayoutListener",
        )

        // Hide binding (covered) with bypass provider active -> proxy torn down, NO_HIDE_DESCENDANTS kept across prop update.
        group.customBypassProvider = bypassProvider
        am.setEnabledForTest(true)
        requireEquals(true, container.interceptHoverForDisabledProxy, "proxy re-activated before hide")
        nv.flags = FLAG_DISABLED or FLAG_COVERED
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(encodeExnvTail(false, upserts = listOf(Triple(2, "test-box", "{\"v\":\"2\"}"))), deltaWhole = false)
        host.sync(failClosed = true)
        requireEquals(View.GONE, container.visibility, "covered binding hidden")
        requireEquals(
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS,
            container.importantForAccessibility,
            "hidden binding keeps NO_HIDE_DESCENDANTS after Step 3 prop update",
        )
        requireEquals(false, container.interceptHoverForDisabledProxy, "hidden binding disables proxy hover")
        requireEquals(true, group.isEnabled, "hidden binding restores bypassed view enabled state")
        requireEquals(0, container.viewTreeObserver.listenerCountForTest(), "hidden binding detaches layout listener")

        host.onDestroy()
    }

    private fun testSvgAccessibleName() {
        val view = ExactCanvasView(Context()).apply { setSizeForTest(100, 100) }
        val scene = SceneState().apply { roots = intArrayOf(1) }
        val svg = addNode(scene, 1, kind = KIND_SVG)
        val ax = CanvasAccessibility(view, scene, GestureController(), { _, _, _ -> }, { _, _ -> })
        fun readImage(): AccessibilityNodeInfo? {
            scene.revision++
            return ax.createAccessibilityNodeInfo(svg.id)
        }
        svg.role = ROLE_IMAGE
        for (name in listOf("Food", "Lunch")) {
            svg.label = name
            val info = requireNotNull(readImage()) { "Named SVG missing" }
            requireEquals("android.widget.ImageView", info.className, "SVG class")
            requireEquals(name, info.contentDescription, "SVG name")
        }
        svg.flags = FLAG_AX_HIDDEN
        requireEquals(null, readImage(), "Hidden SVG")
        svg.flags = 0
        svg.label = ""
        svg.role = ROLE_NONE
        requireEquals(null, readImage(), "Decorative SVG")
    }

    private fun testCanvasAccessibilityVisibleIndexAndHoverOverflowAndLiftedReorder() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        val am = ctx.getAccessibilityManagerForTest()
        am.setEnabledForTest(true)
        am.setTouchExplorationEnabledForTest(true)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(200, 200) }
        val scene = SceneState().apply { trackNativeViews = true }
        val gestures = GestureController()

        // Zero-height non-clipping wrapper (3) with overflowing pressable button (4) over native view (2).
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(2, 3))
        addNode(scene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        addNode(scene, 3, parentId = 1, x = 0f, y = 0f, w = 100f, h = 0f, children = intArrayOf(4))
        val btn = addNode(scene, 4, parentId = 3, kind = KIND_BUTTON, x = 0f, y = 0f, w = 50f, h = 40f, flags = FLAG_PRESSABLE)
        btn.label = "OverflowAction"
        scene.roots = intArrayOf(1)

        val ax = CanvasAccessibility(
            view = canvasView,
            scene = scene,
            gestures = gestures,
            onPress = { _, _, _ -> },
            onScrollAction = { _, _ -> },
        )
        val exposed = ax.exposedVirtualIds()
        requireTrue(4 in exposed) { "collectAx exposes overflowing button inside zero-height wrapper: $exposed" }
        requireEquals(4, ax.getVirtualViewAt(25f, 20f), "getVirtualViewAt resolves exposed overflowing button")

        val hoverBtn = MotionEvent.obtain(10L, 10L, MotionEvent.ACTION_HOVER_ENTER, 25f, 20f, 0)
        hoverBtn.setSource(InputDevice.SOURCE_TOUCHSCREEN)
        requireEquals(true, ax.dispatchHoverEvent(hoverBtn), "dispatchHoverEvent claims overflowing button")
        requireEquals(false, ax.lastHoverWasNativePassthrough, "overflowing button does not pass through")

        val hoverNv = MotionEvent.obtain(10L, 20L, MotionEvent.ACTION_HOVER_MOVE, 25f, 70f, 0)
        hoverNv.setSource(InputDevice.SOURCE_TOUCHSCREEN)
        requireEquals(false, ax.dispatchHoverEvent(hoverNv), "uncovered native region returns false from canvas hover")
        requireEquals(true, ax.lastHoverWasNativePassthrough, "uncovered native region sets passthrough flag")

        // Lifted reorder row (5) covers button (6) until hiddenReorderRowId == 5.
        val s2 = SceneState().apply { trackNativeViews = true }
        val g2 = GestureController()
        addNode(s2, 1, w = 200f, h = 200f, children = intArrayOf(6, 5))
        val underBtn = addNode(s2, 6, parentId = 1, kind = KIND_BUTTON, x = 0f, y = 0f, w = 100f, h = 50f, flags = FLAG_PRESSABLE)
        underBtn.label = "Under"
        addNode(s2, 5, parentId = 1, x = 0f, y = 0f, w = 100f, h = 50f).bgColor = 0xFF000000.toInt()
        s2.roots = intArrayOf(1)
        val ax2 = CanvasAccessibility(canvasView, s2, g2, { _, _, _ -> }, { _, _ -> })
        requireTrue(6 !in ax2.exposedVirtualIds()) { "non-lifted opaque row covers underlying button" }
        requireEquals(0, hitTestScene(s2, 0, { null }, 50f, 25f, hiddenReorderRowId = 0).pressableId, "non-lifted row blocks pointer")

        g2.hiddenReorderRowId = 5
        ax2.markGeometryStale()
        requireTrue(6 in ax2.exposedVirtualIds()) { "lifted reorder row un-occludes underlying button in collectAx" }
        requireEquals(6, hitTestScene(s2, 0, { null }, 50f, 25f, hiddenReorderRowId = 5).pressableId, "lifted row unblocks pointer")
    }

    private fun testFadingParent500SiblingsLinearBackdropScalingAndFailLoudApi() {
        // 1. 500 disjoint children (250 native views + 250 opaque Contract boxes) under a 50%-opacity parent.
        val scene = SceneState()
        val count = 500
        val childIds = IntArray(count) { it + 2 }
        addNode(scene, 1, w = 400f, h = count * 40f, opacity = 0.5f, children = childIds)
        for (i in 0 until count) {
            val id = i + 2
            val isNv = (i and 1) == 0
            val n = addNode(
                scene,
                id,
                parentId = 1,
                kind = if (isNv) KIND_NATIVE_VIEW else KIND_BOX,
                x = 0f,
                y = i * 40f,
                w = 300f,
                h = 36f,
            )
            n.bgColor = if (isNv) 0xFF0000FF.toInt() else 0xFFFF0000.toInt()
        }
        scene.roots = intArrayOf(1)

        val cache = OcclusionSyncCache()
        for (i in 0 until count step 2) {
            val plan = resolveNativeBackdropPlan(scene, i + 2, cache = cache)
            requireEquals(0.5f, plan.containerAlpha, "disjoint fading native view folds 0.5 alpha")
            requireEquals(0, plan.layers.size, "disjoint fading native view needs zero extra layers")
        }
        requireEquals(
            0,
            cache.lastBackdropCandidateVisits,
            "500 vertical disjoint siblings under fading parent visit zero non-overlapping candidates",
        )
        requireTrue(cache.lastBackdropCandidateAttempts <= count * 6) {
            "500 vertical disjoint siblings stay O(N) attempted candidates (quadratic would exceed 60,000), got ${cache.lastBackdropCandidateAttempts}"
        }

        // 1b. 500 disjoint HORIZONTAL siblings at identical Y under a 50%-opacity parent (2D spatial grid).
        val hScene = SceneState()
        val hIds = IntArray(count) { it + 2 }
        addNode(hScene, 1, w = count * 40f, h = 100f, opacity = 0.5f, children = hIds)
        for (i in 0 until count) {
            val id = i + 2
            val isNv = (i and 1) == 0
            val n = addNode(
                hScene,
                id,
                parentId = 1,
                kind = if (isNv) KIND_NATIVE_VIEW else KIND_BOX,
                x = i * 40f,
                y = 0f,
                w = 36f,
                h = 80f,
            )
            n.bgColor = if (isNv) 0xFF0000FF.toInt() else 0xFFFF0000.toInt()
        }
        hScene.roots = intArrayOf(1)
        val hCache = OcclusionSyncCache()
        val occVisits = IntArray(1)
        for (i in 0 until count step 2) {
            val id = i + 2
            val x = i * 40f
            requireEquals(
                false,
                hScene.coveredByLaterSibling(
                    id, x, 0f, x + 36f, 80f,
                    strictOpaqueUnrounded = true,
                    requirePointerOpaque = true,
                    cache = hCache,
                    visitCounter = occVisits,
                ),
                "horizontal disjoint sibling not occluded",
            )
            val plan = resolveNativeBackdropPlan(hScene, id, cache = hCache)
            requireEquals(0.5f, plan.containerAlpha, "horizontal disjoint fading native view folds 0.5 alpha")
            requireEquals(0, plan.layers.size, "horizontal disjoint fading native view needs zero extra layers")
        }
        requireEquals(0, hCache.lastBackdropCandidateVisits, "horizontal disjoint siblings visit zero overlapping candidates")
        requireTrue(hCache.lastBackdropCandidateAttempts <= count * 6) {
            "500 horizontal disjoint siblings stay O(N) attempted candidates in 2D grid (quadratic would exceed 60,000), got ${hCache.lastBackdropCandidateAttempts}"
        }
        requireTrue(occVisits[0] <= count * 6) {
            "500 horizontal disjoint siblings stay O(N) in regular 2D occlusion pass (quadratic would exceed 30,000), got ${occVisits[0]}"
        }

        // 2. Seeded differential parity: cached vs uncached resolveNativeBackdropPlan across overlapping
        // native views, videos, and translucent multi-child earlier-sibling groups.
        val rng = Random(0x5EED1024L)
        val sDiff = SceneState()
        val nSib = 36
        val sibIds = IntArray(nSib) { it + 2 }
        addNode(sDiff, 1, w = 300f, h = 600f, opacity = 0.5f, children = sibIds).bgColor = 0xFFFFFFFF.toInt()
        var nextChildId = 100
        for (i in 0 until nSib) {
            val id = i + 2
            val kind = when (i % 4) {
                0 -> KIND_NATIVE_VIEW
                1 -> KIND_VIDEO
                else -> KIND_BOX
            }
            val y = (rng.nextInt(20) * 20).toFloat()
            val h = (20 + rng.nextInt(80)).toFloat()
            val n = addNode(
                sDiff,
                id,
                parentId = 1,
                kind = kind,
                x = (rng.nextInt(5) * 20).toFloat(),
                y = y,
                w = 120f,
                h = h,
                opacity = if (rng.nextBoolean()) 1f else 0.7f,
            )
            n.bgColor = if (kind != KIND_BOX && rng.nextBoolean()) 0 else (0xFF000000.toInt() or rng.nextInt(0xFFFFFF))
            if (kind == KIND_BOX && n.opacity < 0.999f) {
                val c1 = nextChildId++
                val c2 = nextChildId++
                n.children = intArrayOf(c1, c2)
                addNode(sDiff, c1, parentId = id, x = 0f, y = 0f, w = 80f, h = 40f).bgColor = 0xFFFF0000.toInt()
                addNode(sDiff, c2, parentId = id, x = 10f, y = 5f, w = 80f, h = 40f).bgColor = 0xFF0000FF.toInt()
            }
        }
        sDiff.roots = intArrayOf(1)
        val diffCache = OcclusionSyncCache()
        for (i in 0 until nSib step 4) {
            val id = i + 2
            val uncached = resolveNativeBackdropPlan(sDiff, id, cache = null)
            val cached = resolveNativeBackdropPlan(sDiff, id, cache = diffCache)
            requireEquals(uncached.containerAlpha, cached.containerAlpha, "cached backdrop containerAlpha parity node=$id")
            requireEquals(uncached.contentAlpha, cached.contentAlpha, "cached backdrop contentAlpha parity node=$id")
            requireEquals(uncached.needsRootSaveLayer, cached.needsRootSaveLayer, "cached backdrop needsRootSaveLayer parity node=$id")
            requireEquals(uncached.layers.size, cached.layers.size, "cached backdrop layer count parity node=$id")
            for (k in uncached.layers.indices) {
                requireTrue(uncached.layers[k].sameAs(cached.layers[k])) {
                    "cached backdrop layer[$k] mismatch on node=$id"
                }
            }
        }

        // 3. P13 fail-loud checks on unsupported ExactNativeApi entry points.
        var firstFrameRejected = false
        try {
            ExactNativeFactory.of<TestNativeModule>(firstFrame = true) { _, _, _ -> throw AssertionError("unreachable") }
        } catch (_: IllegalArgumentException) {
            firstFrameRejected = true
        }
        requireTrue(firstFrameRejected) { "ExactNativeFactory(firstFrame = true) must fail loudly (P13)" }

        val ctx = Context()
        val mod = TestNativeModule(syncModuleContext(ctx)) { _, _ -> RecordingChildView(ctx) }
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(200, 200) }
        rootLayout.addView(canvasView)
        val sApi = SceneState()
        addNode(sApi, 1, w = 200f, h = 200f, children = intArrayOf(2))
        addNode(sApi, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 80f)
        sApi.roots = intArrayOf(1)
        sApi.nativeViewIds = hashSetOf(2)
        sApi.nativeViewLayoutSeq++
        sApi.nativeViewTopologySeq++
        val apiHost = ExactNativeViewHost(
            context = ctx,
            packageName = "dev.exact.test",
            rootLayout = rootLayout,
            scene = sApi,
            canvasView = canvasView,
            onNativeEvent = { _, _, _, _, _ -> },
            moduleFactory = { mod },
            moduleContext = syncModuleContext(ctx),
        )
        apiHost.applyTail(encodeExnvTail(true, upserts = listOf(Triple(2, "test-box", "{}"))), deltaWhole = true)
        apiHost.sync(failClosed = true)
        val sizes = mutableListOf<Pair<Float, Float>>()
        apiHost.shared.onIntrinsicSize = { rev, id, gen, w, h ->
            check(rev == sApi.revision && id == 2 && gen == sApi.nodes[2]?.generation)
            sizes.add(w to h)
        }
        val sink = requireNotNull(mod.lastEvents)
        sink.intrinsicSize(100f, 50f)
        sink.intrinsicSize(100f, 50f)
        requireTrue(runCatching { sink.intrinsicSize(Float.NaN, 50f) }.isFailure) { "invalid size" }
        apiHost.onDestroy()
        sink.intrinsicSize(20f, 20f)
        requireEquals(listOf(100f to 50f), sizes, "ignore duplicate sizes and retired mounts")
    }

    private fun testTransparentNativeOverEarlierUnderlaysAndTranslucentSiblingGroups() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(400, 400) }
        rootLayout.addView(canvasView)
        val scene = SceneState()
        val host = ExactNativeViewHost(
            context = ctx,
            packageName = "dev.exact.test",
            rootLayout = rootLayout,
            scene = scene,
            canvasView = canvasView,
            onNativeEvent = { _, _, _, _, _ -> },
            moduleFactory = { mc -> TestNativeModule(mc) { _, _ -> RecordingChildView(ctx, 0xFF123456.toInt()) } },
            moduleContext = syncModuleContext(ctx),
        )

        // Case 1: Transparent native view (3) overlapping earlier native view (2) on WHITE parent (1).
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(2, 3)).bgColor = 0xFFFFFFFF.toInt()
        addNode(scene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        addNode(scene, 3, parentId = 1, kind = KIND_NATIVE_VIEW, x = 20f, y = 20f, w = 100f, h = 100f)
        scene.roots = intArrayOf(1)
        scene.nativeViewIds = hashSetOf(2, 3)
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(
            encodeExnvTail(true, upserts = listOf(Triple(2, "test-box", "{}"), Triple(3, "test-box", "{}"))),
            deltaWhole = true,
        )
        host.sync(failClosed = true)

        val upperContainer = (0 until rootLayout.childCount)
            .map { rootLayout.getChildAt(it) }
            .filterIsInstance<NativeViewport>()
            .last().container
        val c1 = Canvas()
        upperContainer.draw(c1)
        val rootLayerIdx = c1.ops.indexOfFirst { it.op == "saveLayer" }
        val whiteIdx = c1.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFFFFFFFF.toInt() }
        val clearIdx = c1.ops.indexOfFirst { it.isClear && it.l == -20f && it.t == -20f && it.r == 80f && it.b == 80f }
        val childIdx = c1.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFF123456.toInt() }
        val restoreIdx = c1.ops.indexOfLast { it.op == "restore" }
        requireTrue(rootLayerIdx >= 0 && whiteIdx > rootLayerIdx && clearIdx > whiteIdx && childIdx > clearIdx && restoreIdx > childIdx) {
            "Transparent native view over earlier native view must punch CLEAR cutout in WHITE backdrop: ${c1.ops}"
        }

        // Case 2: Earlier KIND_VIDEO (10) -> intermediate semi-transparent GREEN box (11) -> transparent native view (12).
        scene.nodes.clear()
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(10, 11, 12)).bgColor = 0xFFFFFFFF.toInt()
        addNode(scene, 10, parentId = 1, kind = KIND_VIDEO, x = 0f, y = 0f, w = 100f, h = 100f)
        addNode(scene, 11, parentId = 1, x = 10f, y = 10f, w = 80f, h = 80f).bgColor = 0x8000FF00.toInt()
        addNode(scene, 12, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        scene.roots = intArrayOf(1)
        scene.nativeViewIds = hashSetOf(12)
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(encodeExnvTail(true, upserts = listOf(Triple(12, "test-box", "{}"))), deltaWhole = true)
        host.sync(failClosed = true)

        val videoOverContainer = (0 until rootLayout.childCount)
            .map { rootLayout.getChildAt(it) }
            .filterIsInstance<NativeViewport>()
            .single().container
        val c2 = Canvas()
        videoOverContainer.draw(c2)
        val vRootIdx = c2.ops.indexOfFirst { it.op == "saveLayer" }
        val vWhiteIdx = c2.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFFFFFFFF.toInt() }
        val vClearIdx = c2.ops.indexOfFirst { it.isClear && it.l == 0f && it.r == 100f }
        val vGreenIdx = c2.ops.indexOfFirst { it.op == "drawRect" && it.color == 0x8000FF00.toInt() }
        val vChildIdx = c2.ops.indexOfFirst { it.op == "drawRect" && it.color == 0xFF123456.toInt() }
        requireTrue(vRootIdx >= 0 && vWhiteIdx > vRootIdx && vClearIdx > vWhiteIdx && vGreenIdx > vClearIdx && vChildIdx > vGreenIdx) {
            "Transparent native view over earlier video + intermediate green sibling draws in exact paint order: ${c2.ops}"
        }

        // Case 3: Earlier native view (22) and transparent native view (23) sharing translucent ancestor (21) under WHITE (20).
        val sShared = SceneState()
        addNode(sShared, 20, w = 200f, h = 200f, children = intArrayOf(21)).bgColor = 0xFFFFFFFF.toInt()
        addNode(sShared, 21, parentId = 20, w = 150f, h = 150f, opacity = 0.5f, children = intArrayOf(22, 23)).bgColor = 0xFFFFFF00.toInt()
        addNode(sShared, 22, parentId = 21, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        addNode(sShared, 23, parentId = 21, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        sShared.roots = intArrayOf(20)
        val sharedPlan = resolveNativeBackdropPlan(sShared, 23, cache = OcclusionSyncCache())
        requireEquals(true, sharedPlan.needsRootSaveLayer, "shared translucent ancestor underlay needs root saveLayer")
        val sharedCont = ExactNativeContainer(ctx).apply {
            setSizeForTest(100, 100)
            setBackdropLayers(sharedPlan.layers, 1f, sharedPlan.needsRootSaveLayer)
        }
        val c3 = Canvas()
        sharedCont.draw(c3)
        val sWhite = c3.ops.indexOfFirst { it.color == 0xFFFFFFFF.toInt() }
        val sClearOuter = c3.ops.indexOfFirst { it.isClear }
        val sGroup = c3.ops.indexOfFirst { it.op == "saveLayerAlpha" && it.alpha in 127..128 }
        val sYellow = c3.ops.indexOfFirst { it.color == 0xFFFFFF00.toInt() }
        val sClearInner = c3.ops.indexOfLast { it.isClear }
        requireTrue(sWhite >= 0 && sClearOuter > sWhite && sGroup > sClearOuter && sYellow > sGroup && sClearInner > sYellow) {
            "Shared translucent ancestor clears outer WHITE before group and inner YELLOW inside group: ${c3.ops}"
        }

        // Case 4: Earlier translucent sibling (31, opacity=0.5) with overlapping opaque RED (32) + BLUE (33).
        val sGrp = SceneState()
        addNode(sGrp, 30, w = 200f, h = 200f, children = intArrayOf(31, 34)).bgColor = 0xFFFFFFFF.toInt()
        addNode(sGrp, 31, parentId = 30, w = 100f, h = 100f, opacity = 0.5f, children = intArrayOf(32, 33))
        addNode(sGrp, 32, parentId = 31, w = 100f, h = 100f).bgColor = 0xFFFF0000.toInt()
        addNode(sGrp, 33, parentId = 31, w = 100f, h = 100f).bgColor = 0xFF0000FF.toInt()
        addNode(sGrp, 34, parentId = 30, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        sGrp.roots = intArrayOf(30)
        val grpPlan = resolveNativeBackdropPlan(sGrp, 34, cache = OcclusionSyncCache())
        val grpCont = ExactNativeContainer(ctx).apply {
            setSizeForTest(100, 100)
            setBackdropLayers(grpPlan.layers, 1f, grpPlan.needsRootSaveLayer)
            addView(RecordingChildView(ctx, 0xFF123456.toInt()))
        }
        val c4 = Canvas()
        grpCont.draw(c4)
        val gWhite = c4.ops.indexOfFirst { it.color == 0xFFFFFFFF.toInt() }
        val gOpen = c4.ops.indexOfFirst { it.op == "saveLayerAlpha" && it.alpha in 127..128 }
        val gRed = c4.ops.indexOfFirst { it.color == 0xFFFF0000.toInt() }
        val gBlue = c4.ops.indexOfFirst { it.color == 0xFF0000FF.toInt() }
        val gRestore = c4.ops.indexOfFirst { it.op == "restore" }
        val gChild = c4.ops.indexOfFirst { it.color == 0xFF123456.toInt() }
        requireTrue(gWhite >= 0 && gOpen > gWhite && gRed > gOpen && gBlue > gRed && gRestore > gBlue && gChild > gRestore) {
            "Earlier translucent sibling group isolates opaque RED + BLUE inside ONE saveLayerAlpha(128): ${c4.ops}"
        }

        // Case 5: Single-source-of-truth border parity between ExactNativeContainer and shared drawBoxBorders.
        val strokeP = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG).apply {
            style = android.graphics.Paint.Style.STROKE
        }
        val fillP = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
        for (uniform in listOf(true, false)) {
            val contCanvas = Canvas()
            val refCanvas = Canvas()
            val borderCont = ExactNativeContainer(ctx).apply {
                setSizeForTest(120, 80)
                if (uniform) {
                    setBorder(4f, 4f, 4f, 4f, 0xFF112233.toInt(), 0xFF112233.toInt(), 0xFF112233.toInt(), 0xFF112233.toInt(), 12f)
                } else {
                    setBorder(2f, 4f, 6f, 8f, 0xFFFF0000.toInt(), 0xFF00FF00.toInt(), 0xFF0000FF.toInt(), 0xFFFFFF00.toInt(), -1f)
                }
            }
            borderCont.draw(contCanvas)
            if (uniform) {
                drawBoxBorders(refCanvas, 120f, 80f, 4f, 4f, 4f, 4f, 0xFF112233.toInt(), 0xFF112233.toInt(), 0xFF112233.toInt(), 0xFF112233.toInt(), 12f, strokeP, fillP)
            } else {
                drawBoxBorders(refCanvas, 120f, 80f, 2f, 4f, 6f, 8f, 0xFFFF0000.toInt(), 0xFF00FF00.toInt(), 0xFF0000FF.toInt(), 0xFFFFFF00.toInt(), -1f, strokeP, fillP)
            }
            requireEquals(refCanvas.ops.map { it.toString() }, contCanvas.ops.map { it.toString() }, "border draw parity uniform=$uniform")
        }
        host.onDestroy()
    }

    private fun testOrdinaryDisabledHideCleanupInertAndFastExitAccessibility() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        val am = ctx.getAccessibilityManagerForTest()
        am.setEnabledForTest(true)
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(400, 400) }
        rootLayout.addView(canvasView)
        val scene = SceneState()
        var mountedGroup: RecordingChildView? = null
        val host = ExactNativeViewHost(
            context = ctx,
            packageName = "dev.exact.test",
            rootLayout = rootLayout,
            scene = scene,
            canvasView = canvasView,
            onNativeEvent = { _, _, _, _, _ -> },
            moduleFactory = { mc -> TestNativeModule(mc) { _, _ -> RecordingChildView(ctx).also { mountedGroup = it } } },
            moduleContext = syncModuleContext(ctx),
        )

        // 1. Ordinary disabled binding (no custom bypass provider) cleans up layout listener and
        // descendant delegates when hidden without changing props.
        addNode(scene, 1, w = 200f, h = 200f, children = intArrayOf(2))
        val nv = addNode(scene, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 80f, flags = FLAG_DISABLED)
        scene.roots = intArrayOf(1)
        scene.nativeViewIds = hashSetOf(2)
        scene.nativeViewLayoutSeq++
        scene.nativeViewTopologySeq++
        host.applyTail(encodeExnvTail(true, upserts = listOf(Triple(2, "test-box", "{}"))), deltaWhole = true)
        host.sync(failClosed = true)

        val container = (rootLayout.getChildAt(0) as NativeViewport).container
        val group = requireNotNull(mountedGroup)
        val clickableChild = View(ctx).apply { isClickable = true }
        group.addView(clickableChild)
        container.addChildrenForAccessibility(ArrayList())
        requireEquals(1, container.viewTreeObserver.listenerCountForTest(), "ordinary disabled binding attaches layout listener")
        requireTrue(clickableChild.accessibilityDelegate != null) { "ordinary disabled binding wraps descendant delegate" }

        nv.flags = FLAG_DISABLED or FLAG_COVERED
        scene.nativeViewLayoutSeq++
        host.sync(failClosed = true)
        requireEquals(View.GONE, container.visibility, "ordinary disabled binding hidden on cover")
        requireEquals(0, container.viewTreeObserver.listenerCountForTest(), "hiding ordinary disabled binding detaches layout listener")
        requireEquals(null, clickableChild.accessibilityDelegate, "hiding ordinary disabled binding restores descendant delegate")

        // 2. Visible disabled + inert binding attaches no layout listener and never mutates isEnabled.
        val bypassProvider = object : AccessibilityNodeProvider() {}
        group.customBypassProvider = bypassProvider
        nv.flags = FLAG_DISABLED
        nv.inert = true
        scene.nativeViewLayoutSeq++
        host.sync(failClosed = true)
        requireEquals(View.VISIBLE, container.visibility, "disabled inert binding remains visible")
        requireEquals(0, container.viewTreeObserver.listenerCountForTest(), "inert disabled binding attaches zero layout listeners")
        requireEquals(true, group.isEnabled, "inert disabled binding does not mutate child isEnabled")
        requireEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, container.importantForAccessibility, "inert hides descendants")

        // 3. Fast-exit skips delegate walk when accessibility is OFF, then reconciles on accessibility ON.
        group.customBypassProvider = null
        nv.flags = 0
        nv.inert = false
        scene.nativeViewLayoutSeq++
        am.setEnabledForTest(false)
        host.sync(failClosed = true)
        group.accessibilityDelegate = null
        host.sync(failClosed = false)
        requireEquals(null, group.accessibilityDelegate, "fast-exit skips accessibility delegate walk while ax OFF")
        am.setEnabledForTest(true)
        requireTrue(group.accessibilityDelegate is SharedNativeModuleState.ChildAccessibilityDelegate) {
            "accessibility ON listener immediately restores root ChildAccessibilityDelegate"
        }
        host.onDestroy()
    }

    private fun testZeroHeightWrapperOcclusionScaleZeroAndPlainAppParity() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        val am = ctx.getAccessibilityManagerForTest()
        am.setEnabledForTest(true)
        am.setTouchExplorationEnabledForTest(true)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(200, 200) }

        // 1. Zero-height non-clipping wrapper (3) with overflowing opaque child (4) occludes lower button (2).
        val s1 = SceneState()
        val g1 = GestureController()
        addNode(s1, 1, w = 200f, h = 200f, children = intArrayOf(2, 3))
        val lowerBtn = addNode(s1, 2, parentId = 1, kind = KIND_BUTTON, x = 0f, y = 0f, w = 100f, h = 50f, flags = FLAG_PRESSABLE)
        lowerBtn.label = "Covered"
        addNode(s1, 3, parentId = 1, x = 0f, y = 0f, w = 100f, h = 0f, children = intArrayOf(4))
        addNode(s1, 4, parentId = 3, x = 0f, y = 0f, w = 100f, h = 60f).bgColor = 0xFF000000.toInt()
        s1.roots = intArrayOf(1)
        requireEquals(true, s1.coveredByLaterSibling(2, 0f, 0f, 100f, 50f, forAccessibility = true), "uncached occlusion sees zero-height wrapper overflow")
        requireEquals(
            true,
            s1.coveredByLaterSibling(2, 0f, 0f, 100f, 50f, forAccessibility = true, cache = OcclusionSyncCache()),
            "cached occlusion sees zero-height wrapper overflow",
        )
        val ax1 = CanvasAccessibility(canvasView, s1, g1, { _, _, _ -> }, { _, _ -> })
        requireTrue(2 !in ax1.exposedVirtualIds()) {
            "collectAx hides button fully covered by overflowing opaque child of zero-height wrapper: ${ax1.exposedVirtualIds()}"
        }

        // 2. gt.scale <= 0f (0f and -1f) rejected consistently across hitTest, collectAx, hitVirtualAt,
        // NativeViewGeometry, and resolveNativeBackdropPlan.
        for (badScale in listOf(0f, -1f)) {
            val s2 = SceneState()
            val g2 = GestureController()
            addNode(s2, 1, w = 200f, h = 200f, children = intArrayOf(2, 3))
            val btn = addNode(s2, 2, parentId = 1, kind = KIND_BUTTON, x = 10f, y = 10f, w = 80f, h = 40f, flags = FLAG_PRESSABLE)
            btn.label = "Scaled"
            val nv = addNode(s2, 3, parentId = 1, kind = KIND_NATIVE_VIEW, x = 10f, y = 60f, w = 80f, h = 40f)
            s2.roots = intArrayOf(1)
            val tf: (Int) -> GestureController.TransformState? = { id ->
                if (id == 2 || id == 3) GestureController.TransformState().apply { scale = badScale } else null
            }
            g2.testTransforms = mapOf(2 to tf(2)!!, 3 to tf(3)!!)
            requireEquals(0, hitTestScene(s2, 0, tf, 50f, 30f).pressableId, "hitTest rejects scale=$badScale")
            val ax2 = CanvasAccessibility(canvasView, s2, g2, { _, _, _ -> }, { _, _ -> })
            requireTrue(2 !in ax2.exposedVirtualIds()) { "collectAx rejects scale=$badScale" }
            requireEquals(AccessibilityNodeProvider.HOST_VIEW_ID, ax2.getVirtualViewAt(50f, 30f), "hitVirtualAt rejects scale=$badScale")
            requireEquals(null, ExactNativeViewHost.projectNativeViewGeometry(s2, nv, transformFor = tf), "projectNativeViewGeometry rejects scale=$badScale")
            requireEquals(0f, resolveNativeBackdropPlan(s2, 3, transformFor = tf).containerAlpha, "backdrop rejects scale=$badScale")
        }

        // 3. Native-view-enabled build on a screen without live native views (`trackNativeViews = false`):
        // overflow, scale, and hiddenReorderRowId consistency (plain stub parity runs in jvm_regressions.rs).
        val sPlain = SceneState().apply { trackNativeViews = false }
        val gPlain = GestureController()
        addNode(sPlain, 1, w = 200f, h = 200f, children = intArrayOf(2, 3))
        addNode(sPlain, 2, parentId = 1, x = 0f, y = 0f, w = 100f, h = 0f, children = intArrayOf(4))
        val pBtn = addNode(sPlain, 4, parentId = 2, kind = KIND_BUTTON, x = 0f, y = 0f, w = 80f, h = 40f, flags = FLAG_PRESSABLE)
        pBtn.label = "PlainOverflow"
        addNode(sPlain, 3, parentId = 1, x = 0f, y = 0f, w = 80f, h = 40f).bgColor = 0xFF000000.toInt()
        sPlain.roots = intArrayOf(1)
        val axPlain = CanvasAccessibility(canvasView, sPlain, gPlain, { _, _, _ -> }, { _, _ -> })
        requireTrue(4 !in axPlain.exposedVirtualIds()) { "plain app hides covered overflow button" }
        requireEquals(0, hitTestScene(sPlain, 0, { null }, 40f, 20f).pressableId, "plain app blocks covered overflow pointer")
        gPlain.hiddenReorderRowId = 3
        axPlain.markGeometryStale()
        requireTrue(4 in axPlain.exposedVirtualIds()) { "plain app exposes overflow button when covering row lifts" }
        requireEquals(4, axPlain.getVirtualViewAt(40f, 20f), "plain app hitVirtualAt hits un-occluded overflow button")
        requireEquals(4, hitTestScene(sPlain, 0, { null }, 40f, 20f, hiddenReorderRowId = 3).pressableId, "plain app hitTest hits un-occluded overflow button")

        // 4. Rounded & translucent native views over <video> do not trigger strict occlusion, and
        // circular native views expose corner buttons in TalkBack while occluding interior buttons.
        val sMix = SceneState().apply { trackNativeViews = true }
        addNode(sMix, 1, w = 200f, h = 200f, children = intArrayOf(2, 3, 4, 5))
        addNode(sMix, 2, parentId = 1, kind = KIND_VIDEO, x = 0f, y = 0f, w = 100f, h = 100f)
        val cornerBtn = addNode(sMix, 3, parentId = 1, kind = KIND_BUTTON, x = 0f, y = 0f, w = 12f, h = 12f, flags = FLAG_PRESSABLE)
        cornerBtn.label = "Corner"
        val centerBtn = addNode(sMix, 4, parentId = 1, kind = KIND_BUTTON, x = 30f, y = 30f, w = 40f, h = 40f, flags = FLAG_PRESSABLE)
        centerBtn.label = "Center"
        val circleNv = addNode(sMix, 5, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        circleNv.bgColor = 0xFF0000FF.toInt()
        circleNv.setUniformRadius(50f)
        sMix.roots = intArrayOf(1)
        requireEquals(
            false,
            sMix.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
            "rounded native view does not strictly occlude equal-sized video",
        )
        circleNv.setUniformRadius(0f)
        circleNv.bgColor = 0xF50000FF.toInt()
        requireEquals(
            false,
            sMix.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true),
            "translucent (alpha=245) native view does not strictly occlude video",
        )
        circleNv.bgColor = 0xFF0000FF.toInt()
        requireEquals(
            true,
            sMix.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, hiddenReorderRowId = 0),
            "opaque unrounded native view occludes video",
        )
        requireEquals(
            false,
            sMix.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, hiddenReorderRowId = 5),
            "lifted reorder row does not occlude video",
        )

        circleNv.setUniformRadius(50f)
        val axMix = CanvasAccessibility(canvasView, sMix, GestureController(), { _, _, _ -> }, { _, _ -> })
        val mixExposed = axMix.exposedVirtualIds()
        requireTrue(3 in mixExposed) { "TalkBack exposes corner button peeking around circular native view: $mixExposed" }
        requireTrue(4 !in mixExposed) { "TalkBack hides interior button fully covered by circular native view: $mixExposed" }
        requireEquals(3, axMix.getVirtualViewAt(4f, 4f), "TalkBack hitVirtualAt resolves corner button around circular native view")
        val hoverCorner = MotionEvent.obtain(30L, 30L, MotionEvent.ACTION_HOVER_ENTER, 4f, 4f, 0)
        hoverCorner.setSource(InputDevice.SOURCE_TOUCHSCREEN)
        requireEquals(true, axMix.dispatchHoverEvent(hoverCorner), "TalkBack hover claims corner button around circular native view")

        // 5. Overlapping opaque native siblings inside a transparent 0.5-opacity parent cut out
        // the overlap from the lower sibling's opacity group (no 0.75 double-blend).
        val sOvl = SceneState()
        addNode(sOvl, 1, w = 200f, h = 200f, opacity = 0.5f, children = intArrayOf(2, 3))
        val nvLower = addNode(sOvl, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        nvLower.bgColor = 0xFFFF0000.toInt()
        val nvUpper = addNode(sOvl, 3, parentId = 1, kind = KIND_NATIVE_VIEW, x = 50f, y = 0f, w = 100f, h = 100f)
        nvUpper.bgColor = 0xFF0000FF.toInt()
        sOvl.roots = intArrayOf(1)
        val uncachedOvl = resolveNativeBackdropPlan(sOvl, 2, cache = null)
        val cachedOvl = resolveNativeBackdropPlan(sOvl, 2, cache = OcclusionSyncCache())
        requireEquals(0.5f, cachedOvl.containerAlpha, "transparent group folds 0.5 containerAlpha")
        requireEquals(true, cachedOvl.needsRootSaveLayer, "upper native cutout opens rootSave")
        requireEquals(1, uncachedOvl.finalCutouts.size, "lower opaque native view records upper opaque native final cutout")
        requireEquals(1, cachedOvl.finalCutouts.size, "cached backdrop matches uncached for upper opaque native cutout")
        requireEquals(0, cachedOvl.canvasPunchExclusions.size, "upper KIND_NATIVE_VIEW does NOT enter canvasPunchExclusions")
        requireTrue(uncachedOvl.finalCutouts[0].sameAs(cachedOvl.finalCutouts[0])) { "cached and uncached upper native cutout match" }
        val ovlCont = ExactNativeContainer(ctx).apply {
            setSizeForTest(100, 100)
            bgColor = 0xFFFF0000.toInt()
            setBackdropLayers(cachedOvl.layers, 1f, cachedOvl.needsRootSaveLayer, cachedOvl.finalCutouts)
            addView(RecordingChildView(ctx, 0xFF123456.toInt()))
        }
        val ovlCanvas = Canvas()
        ovlCont.draw(ovlCanvas)
        val oSave = ovlCanvas.ops.indexOfFirst { it.op == "saveLayer" }
        val oRed = ovlCanvas.ops.indexOfFirst { it.color == 0xFFFF0000.toInt() }
        val oClear = ovlCanvas.ops.indexOfFirst { it.isClear && it.l == 50f && it.r == 150f }
        val oRestore = ovlCanvas.ops.indexOfLast { it.op == "restore" }
        requireTrue(oSave >= 0 && oRed > oSave && oClear > oRed && oRestore > oClear) {
            "Lower opaque native view opens rootSave -> RED -> CLEAR [50..150] -> restore: ${ovlCanvas.ops}"
        }
        nvUpper.bgColor = 0
        requireEquals(0, resolveNativeBackdropPlan(sOvl, 2, cache = OcclusionSyncCache()).finalCutouts.size, "transparent upper native view never cuts out lower native view")

        // 6. canCull parity (overflow-aware), scale<=0 punch-hole skip, and flush right/bottom rounded fullCoverage.
        val sCull = SceneState()
        val nonClipWrapper = addNode(sCull, 1, w = 100f, h = 100f, children = intArrayOf(2))
        val leafChild = addNode(sCull, 2, parentId = 1, w = 50f, h = 50f)
        requireEquals(true, nonClipWrapper.canCull(sCull, null), "in-bounds non-clipping wrapper remains cullable")
        requireEquals(true, leafChild.canCull(sCull, null), "leaf child remains cullable")
        leafChild.y = -150f
        sCull.revision++
        requireEquals(false, nonClipWrapper.canCull(sCull, null), "non-clipping wrapper with overflowing child is never culled")
        nonClipWrapper.clipEnabled = true
        sCull.revision++
        requireEquals(true, nonClipWrapper.canCull(sCull, null), "clipping container remains cullable even with overflowing child")

        val sPunch = SceneState()
        val pRoot = addNode(sPunch, 1, w = 200f, h = 200f, children = intArrayOf(2))
        addNode(sPunch, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        sPunch.roots = intArrayOf(1)
        var punched = 0
        punchNativeViewDescendantsGeometry(
            canvas = Canvas(),
            scene = sPunch,
            container = pRoot,
            wPx = 200f,
            hPx = 200f,
            density = 1f,
            viewHeightPx = 200f,
            rootOverride = 0,
            hiddenReorderRowId = 0,
            ancestorCheck = { it == 1 },
            isVisible = { true },
            transformFor = { id -> if (id == 2) GestureController.TransformState().apply { scale = -1f } else null },
            punchLeaf = { _, _, _, _ -> punched++ },
        )
        requireEquals(0, punched, "punchNativeViewDescendantsGeometry skips gt.scale <= 0f native views")

        val sFlush = SceneState()
        val ancFlush = addNode(sFlush, 1, w = 100f, h = 100f, children = intArrayOf(2))
        ancFlush.bgColor = 0xFFFFFFFF.toInt()
        ancFlush.radiusTL = 16f
        ancFlush.radiusTR = 16f
        addNode(sFlush, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 50f, y = 50f, w = 50f, h = 50f)
        sFlush.roots = intArrayOf(1)
        val flushPlan = resolveNativeBackdropPlan(sFlush, 2, cache = OcclusionSyncCache())
        requireEquals(1, flushPlan.layers.size, "flush native view inherits white ancestor layer")
        requireEquals(true, flushPlan.layers[0].fullCoverage, "flush right/bottom edge keeps fullCoverage when unrounded on that corner")
    }

    // Evaluates premultiplied Porter-Duff SrcOver + CLEAR + saveLayer/saveLayerAlpha ops at (px, py).
    private fun evalCanvasPixelPremul(ops: List<Canvas.DrawOp>, px: Float, py: Float): FloatArray {
        val stack = ArrayList<Pair<Float, FloatArray>>()
        stack.add(1f to floatArrayOf(0f, 0f, 0f, 0f))
        for (op in ops) {
            when (op.op) {
                "saveLayer" -> stack.add(1f to floatArrayOf(0f, 0f, 0f, 0f))
                "saveLayerAlpha" -> stack.add((op.alpha / 255f) to floatArrayOf(0f, 0f, 0f, 0f))
                "restore" -> if (stack.size > 1) {
                    val (la, src) = stack.removeAt(stack.size - 1)
                    val dst = stack[stack.size - 1].second
                    val sa = src[3] * la
                    for (c in 0..2) dst[c] = src[c] * la + dst[c] * (1f - sa)
                    dst[3] = sa + dst[3] * (1f - sa)
                }
                "drawRect" -> if (px >= op.l && px < op.r && py >= op.t && py < op.b) {
                    val dst = stack[stack.size - 1].second
                    if (op.isClear) {
                        for (c in 0..3) dst[c] = 0f
                    } else {
                        val sa = ((op.color ushr 24) and 0xFF) / 255f
                        val sr = ((op.color ushr 16) and 0xFF) / 255f * sa
                        val sg = ((op.color ushr 8) and 0xFF) / 255f * sa
                        val sb = (op.color and 0xFF) / 255f * sa
                        dst[0] = sr + dst[0] * (1f - sa)
                        dst[1] = sg + dst[1] * (1f - sa)
                        dst[2] = sb + dst[2] * (1f - sa)
                        dst[3] = sa + dst[3] * (1f - sa)
                    }
                }
            }
        }
        return stack[0].second
    }

    private fun testNestedOpacityPixelBlendingRoundedAxOcclusionViewportClipAndOverflowCull() {
        val ctx = Context().apply { resources.displayMetrics.density = 1f }
        // 1. Nested opacity groups: P(WHITE) -> G1(0.5, GREEN) -> G2(0.5) -> [NV(BLUE), Canvas RED (50..100)].
        // Verify exact composited RGBA: x=25 is 0.25 BLUE + 0.25 GREEN + 0.50 WHITE; x=75 is 0.25 RED + 0.25 GREEN + 0.50 WHITE!
        val sNest = SceneState()
        addNode(sNest, 1, w = 200f, h = 200f, children = intArrayOf(2)).bgColor = 0xFFFFFFFF.toInt()
        addNode(sNest, 2, parentId = 1, w = 200f, h = 200f, opacity = 0.5f, children = intArrayOf(3)).bgColor = 0xFF00FF00.toInt()
        addNode(sNest, 3, parentId = 2, w = 200f, h = 200f, opacity = 0.5f, children = intArrayOf(4, 5))
        addNode(sNest, 4, parentId = 3, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f).bgColor = 0xFF0000FF.toInt()
        addNode(sNest, 5, parentId = 3, x = 50f, y = 0f, w = 50f, h = 100f).bgColor = 0xFFFF0000.toInt()
        sNest.roots = intArrayOf(1)
        val nestPlan = resolveNativeBackdropPlan(sNest, 4, cache = OcclusionSyncCache())
        requireEquals(true, nestPlan.needsRootSaveLayer, "nested opacity group cutout requires rootSave")
        requireEquals(1, nestPlan.finalCutouts.size, "nested opacity group emits finalCutout for RED")
        requireEquals(1, nestPlan.canvasPunchExclusions.size, "nested opacity group emits canvasPunchExclusion for RED")

        val nestCont = ExactNativeContainer(ctx).apply {
            setSizeForTest(100, 100)
            bgColor = 0xFF0000FF.toInt()
            setBackdropLayers(nestPlan.layers, 1f, nestPlan.needsRootSaveLayer, nestPlan.finalCutouts)
        }
        val nestCanvas = Canvas()
        nestCont.draw(nestCanvas)
        val nvUncovered = evalCanvasPixelPremul(nestCanvas.ops, 25f, 50f)
        val nvCovered = evalCanvasPixelPremul(nestCanvas.ops, 75f, 50f)
        requireTrue(kotlin.math.abs(nvUncovered[0] - 0.50f) < 0.02f &&
            kotlin.math.abs(nvUncovered[1] - 0.75f) < 0.02f &&
            kotlin.math.abs(nvUncovered[2] - 0.75f) < 0.02f &&
            kotlin.math.abs(nvUncovered[3] - 1.00f) < 0.02f) {
            "Uncovered NV pixel must be 0.25 BLUE + 0.25 GREEN + 0.50 WHITE, got ${nvUncovered.toList()}"
        }
        requireTrue(nvCovered[3] < 0.001f) {
            "Covered NV pixel inside nested opacity group must be cleared to alpha=0, got ${nvCovered.toList()}"
        }
        // Verify BackdropClipOutScratch emits clipOutRect [50..100] on Canvas punch (leaving Canvas untouched in x=50..100 -> 0.25 RED + 0.25 GREEN + 0.50 WHITE).
        val clipCanvas = Canvas()
        val scratch = BackdropClipOutScratch()
        val clipSave = scratch.clipOutAll(clipCanvas, nestPlan.canvasPunchExclusions, 1f, 100f, 100f)
        requireTrue(clipSave >= 0 && clipCanvas.ops.any { it.op == "clipOutRect" && it.l == 50f && it.r == 100f }) {
            "Canvas punch clipOut excludes RED sibling [50..100]: ${clipCanvas.ops}"
        }
        // Rotated rounded Canvas cutout uses clipOutPath.
        val rotCut = NativeViewProjection.BackdropLayer(
            fullCoverage = false, leftDp = 0f, topDp = 0f, rightDp = 40f, bottomDp = 40f,
            radiiDp = FloatArray(8) { 8f }, relMatrix = floatArrayOf(0f, -1f, 60f, 1f, 0f, 10f, 0f, 0f, 1f),
            clipRectDp = floatArrayOf(0f, 0f, 100f, 100f),
        )
        val rotCanvas = Canvas()
        scratch.clipOutAll(rotCanvas, listOf(rotCut), 1f, 100f, 100f)
        requireTrue(rotCanvas.ops.any { it.op == "clipOutPath" }) { "Rotated rounded cutout emits clipOutPath: ${rotCanvas.ops}" }

        // 2. Rounded canvas card hides smaller native view from TalkBack & traversal anchors; peeking corner stays exposed.
        val rootLayout = FrameLayout(ctx)
        val canvasView = ExactCanvasView(ctx).apply { setSizeForTest(200, 200) }
        rootLayout.addView(canvasView)
        val sAx = SceneState()
        addNode(sAx, 1, w = 200f, h = 200f, children = intArrayOf(2, 3, 4))
        val nvCtrl = addNode(sAx, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 50f, y = 50f, w = 80f, h = 80f)
        val card = addNode(sAx, 3, parentId = 1, x = 0f, y = 0f, w = 200f, h = 200f).apply {
            bgColor = 0xFFFFFFFF.toInt()
            setUniformRadius(24f)
        }
        addNode(sAx, 4, parentId = 1, kind = KIND_BUTTON, x = 0f, y = 180f, w = 100f, h = 20f, flags = FLAG_PRESSABLE).label = "After"
        sAx.roots = intArrayOf(1)
        sAx.nativeViewIds = hashSetOf(2)
        val mod = TestNativeModule(syncModuleContext(ctx)) { _, _ -> RecordingChildView(ctx) }
        val host = ExactNativeViewHost(ctx, "com.example.test", rootLayout, sAx, canvasView, { _, _, _, _, _ -> }, moduleFactory = { mod }, moduleContext = syncModuleContext(ctx))
        host.applyTail(encodeExnvTail(whole = true, upserts = listOf(Triple(2, "test-box", "{}"))), deltaWhole = true)
        host.sync(failClosed = true)
        val nvCont = (rootLayout.getChildAt(0) as NativeViewport).container
        requireEquals(View.VISIBLE, nvCont.visibility, "rounded card does not hide native view visually")
        requireEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS, nvCont.importantForAccessibility, "native view fully inside rounded card opaque interior is hidden from TalkBack")
        requireEquals(true, nvCont.hideAccessibilityHover, "native view fully inside rounded card suppresses Explore-by-Touch hover")
        // Move native view into circular card's transparent corner -> exposed to TalkBack again!
        card.setUniformRadius(100f)
        nvCtrl.setBounds(0f, 0f, 40f, 40f)
        sAx.nativeViewLayoutSeq++
        host.sync()
        requireEquals(View.IMPORTANT_FOR_ACCESSIBILITY_NO, nvCont.importantForAccessibility, "native view peeking out circular corner is exposed to TalkBack")
        requireEquals(false, nvCont.hideAccessibilityHover, "peeking native view accepts Explore-by-Touch hover")

        // 3. Circular non-interactive canvas overlay passes transparent corners to native view in BOTH touch and TalkBack;
        //    pressable pill button stays rectangular consistently across BOTH touch and TalkBack.
        val sHit = SceneState().apply { trackNativeViews = true }
        addNode(sHit, 1, w = 100f, h = 100f, children = intArrayOf(2, 3))
        addNode(sHit, 2, parentId = 1, kind = KIND_NATIVE_VIEW, x = 0f, y = 0f, w = 100f, h = 100f)
        val circleOverlay = addNode(sHit, 3, parentId = 1, x = 0f, y = 0f, w = 100f, h = 100f, flags = 0).apply {
            bgColor = 0xFFFFFFFF.toInt()
            setUniformRadius(50f)
        }
        sHit.roots = intArrayOf(1)
        val cornerHit = hitTestScene(sHit, 0, { null }, 4f, 4f, nativeViewsEnabled = true)
        val centerHit = hitTestScene(sHit, 0, { null }, 50f, 50f, nativeViewsEnabled = true)
        requireEquals(2, cornerHit.nativeViewId, "tap in circular card transparent corner reaches native view beneath")
        requireEquals(0, centerHit.nativeViewId, "tap in circular card center blocks native view beneath")
        requireEquals(true, centerHit.hitAny, "tap in circular card center hits canvas card")
        val am = ctx.getAccessibilityManagerForTest()
        am.setEnabledForTest(true)
        am.setTouchExplorationEnabledForTest(true)
        val axHit = CanvasAccessibility(ExactCanvasView(ctx).apply { setSizeForTest(100, 100) }, sHit, GestureController(), { _, _, _ -> }, { _, _ -> })
        val hoverCardCorner = MotionEvent.obtain(40L, 40L, MotionEvent.ACTION_HOVER_ENTER, 4f, 4f, 0).apply { setSource(InputDevice.SOURCE_TOUCHSCREEN) }
        val hoverCardCenter = MotionEvent.obtain(41L, 41L, MotionEvent.ACTION_HOVER_ENTER, 50f, 50f, 0).apply { setSource(InputDevice.SOURCE_TOUCHSCREEN) }
        requireEquals(false, axHit.dispatchHoverEvent(hoverCardCorner), "TalkBack corner passes through circular card to native view")
        requireEquals(true, axHit.dispatchHoverEvent(hoverCardCenter), "TalkBack center hits opaque circular card barrier")
        // Pressable pill button matches Android rectangular hit bounds in both touch and TalkBack.
        circleOverlay.flags = FLAG_PRESSABLE
        requireEquals(3, hitTestScene(sHit, 0, { null }, 4f, 4f, nativeViewsEnabled = true).pressableId, "pressable pill button keeps rectangular touch bounds")
        requireEquals(3, CanvasAccessibility.hitVirtualAt(sHit, 4f, 4f, 100f, 100f, nativeViewsEnabled = true), "pressable pill button keeps rectangular TalkBack bounds")

        // 4. Offscreen native view under non-clipping parent hides via viewport clipping & releases hardware layer.
        nvCtrl.x = 300f
        nvCtrl.y = 0f
        sAx.nativeViewLayoutSeq++
        host.sync()
        requireEquals(View.GONE, nvCont.visibility, "offscreen native view beyond canvas viewport hides")
        requireEquals(0, canvasView.hardwareLayerAcquireCount, "offscreen hidden native view releases hardware layer")
        nvCtrl.x = 10f
        nvCtrl.y = 10f
        nvCtrl.flags = FLAG_DISABLED
        sAx.nativeViewLayoutSeq++
        host.sync()
        requireEquals(View.VISIBLE, nvCont.visibility, "returning onscreen restores visibility")
        requireEquals(1, canvasView.hardwareLayerAcquireCount, "returning onscreen re-acquires hardware layer")

        // 5. Fast-exit sync() reconciles replaced descendant delegate on disabled native view AND preserves canvasPunchExclusions!
        val mountedChild = mod.instances[1]!!.view as RecordingChildView
        val sub = View(ctx)
        mountedChild.addView(sub)
        // Put root in translucent group with opaque later Canvas sibling so canvasPunchExclusions is non-empty!
        sAx.nodes[1]!!.opacity = 0.5f
        card.setBounds(50f, 0f, 50f, 100f)
        card.setUniformRadius(0f)
        nvCtrl.setBounds(0f, 0f, 100f, 100f)
        sAx.nativeViewLayoutSeq++
        host.sync()
        host.sync() // fast-exit path: specsVersion/layoutSeq unchanged!
        requireTrue(sub.accessibilityDelegate is SharedNativeModuleState.ChildAccessibilityDelegate) {
            "fast-exit sync() must install disabled descendant accessibility wrapper"
        }
        val postFastExitClipCanvas = Canvas()
        val fastExitSave = canvasView.nativeViewPunchClipOut?.invoke(postFastExitClipCanvas, 2, 1f, 100f, 100f) ?: -1
        requireTrue(fastExitSave >= 0 && postFastExitClipCanvas.ops.any { it.op == "clipOutRect" && it.l == 50f && it.r == 100f }) {
            "fast-exit accessibility reconciliation must NOT clear canvasPunchExclusions: ${postFastExitClipCanvas.ops}"
        }

        // 6. Later KIND_VIDEO with opaque bgColor does NOT strictly occlude earlier KIND_NATIVE_VIEW;
        //    on sheets (rootOverride != 0), earlier KIND_VIDEO paints its bgColor rather than punching CLEAR.
        val sVid = SceneState()
        addNode(sVid, 1, w = 100f, h = 100f, children = intArrayOf(2, 3))
        addNode(sVid, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f)
        addNode(sVid, 3, parentId = 1, kind = KIND_VIDEO, w = 100f, h = 100f).bgColor = 0xFF000000.toInt()
        sVid.roots = intArrayOf(1)
        requireEquals(false, sVid.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, cache = null), "KIND_VIDEO never strictly occludes earlier native view (uncached)")
        requireEquals(false, sVid.coveredByLaterSibling(2, 0f, 0f, 100f, 100f, strictOpaqueUnrounded = true, cache = OcclusionSyncCache()), "KIND_VIDEO never strictly occludes earlier native view (cached)")

        val sSheetVid = SceneState()
        addNode(sSheetVid, 10, w = 100f, h = 100f, flags = FLAG_DIALOG_ROOT, children = intArrayOf(11, 12))
        addNode(sSheetVid, 11, parentId = 10, kind = KIND_VIDEO, w = 100f, h = 100f).bgColor = 0xFF112233.toInt()
        addNode(sSheetVid, 12, parentId = 10, kind = KIND_NATIVE_VIEW, w = 100f, h = 100f, opacity = 0.5f)
        sSheetVid.roots = intArrayOf(10)
        val sheetPlan = resolveNativeBackdropPlan(sSheetVid, 12, rootOverride = 10, cache = OcclusionSyncCache())
        requireTrue(sheetPlan.layers.none { it.isClear } && sheetPlan.layers.any { it.color == 0xFF112233.toInt() }) {
            "sheet backdrop treats KIND_VIDEO as painted placeholder (no CLEAR): layers=${sheetPlan.layers.map { it.color to it.isClear }}"
        }

        // 7. 1,000-row scroll list keeps O(1) culling on all 999 normal non-clipping parent rows and only disables it on the 1 overflowing row.
        val sList = SceneState()
        val rowCount = 1000
        val rowIds = IntArray(rowCount) { it + 2 }
        addNode(sList, 1, w = 360f, h = 800f, flags = FLAG_SCROLLS, children = rowIds)
        for (i in 0 until rowCount) {
            val rid = i + 2
            val cid = rowCount + 2 + i
            addNode(sList, rid, parentId = 1, y = i * 60f, w = 360f, h = 60f, children = intArrayOf(cid))
            addNode(sList, cid, parentId = rid, y = if (i == 500) -150f else 10f, w = 300f, h = 40f)
        }
        sList.roots = intArrayOf(1)
        var nonCullable = 0
        for (rid in rowIds) if (!sList.nodes[rid]!!.canCull(sList, null)) nonCullable++
        requireEquals(1, nonCullable, "only the 1 row with an overflowing child disables culling out of 1,000 non-clipping parent rows")
        requireEquals(false, sList.nodes[502]!!.canCull(sList, null), "overflowing row 500 is not culled")

        // 8. Non-finite ExactModuleContext.after rejects loudly (P13), safe host diagnostics preserve message,
        //    cyclic traversal graph terminates cleanly, and onDestroy clears canvas callbacks.
        var infRejected = false
        try {
            syncModuleContext(ctx).after(Double.POSITIVE_INFINITY) {}
        } catch (e: IllegalArgumentException) {
            infRejected = e.message == "ExactModuleContext.after delay must be finite"
        }
        requireTrue(infRejected) { "ExactModuleContext.after(+Infinity) must throw IllegalArgumentException (P13)" }
        val safeLog = ExactNativeViewHost.formatNativeViewErrorLog("x-box", "module", IllegalArgumentException("ExactNativeFactory.firstFrame is not supported on Android"))
        requireTrue(safeLog.contains("ExactNativeFactory.firstFrame is not supported on Android")) { "safe host diagnostic preserved: $safeLog" }
        val redactedLog = ExactNativeViewHost.formatNativeViewErrorLog("x-box", "create", IllegalStateException("user_secret_token_99"))
        requireTrue(!redactedLog.contains("user_secret_token_99")) { "arbitrary module exception message stays redacted: $redactedLog" }

        val sCyc = SceneState()
        addNode(sCyc, 1, w = 100f, h = 100f, children = intArrayOf(2))
        addNode(sCyc, 2, parentId = 1, kind = KIND_NATIVE_VIEW, w = 50f, h = 50f, children = intArrayOf(1))
        sCyc.roots = intArrayOf(1)
        val cycAnchors = computeNativeViewTraversalNeighbors(sCyc, setOf(2))
        requireEquals(1, cycAnchors.size, "cyclic traversal graph terminates and returns anchor for node 2")
        host.onDestroy()
        requireEquals(null, canvasView.nativeViewAncestorCheck, "onDestroy clears nativeViewAncestorCheck")
        requireEquals(null, canvasView.nativeViewPreLayerPunch, "onDestroy clears nativeViewPreLayerPunch")
        requireEquals(null, canvasView.nativeViewPunchClipOut, "onDestroy clears nativeViewPunchClipOut")
        requireEquals(null, canvasView.hasVisibleNativeViewAt, "onDestroy clears hasVisibleNativeViewAt")
    }
}
