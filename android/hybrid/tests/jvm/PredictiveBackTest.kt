package exact.android

import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import kotlin.math.abs

private fun requireTrue(condition: Boolean, message: () -> String) {
    if (!condition) throw AssertionError(message())
}

private fun requireEquals(expected: Any?, actual: Any?, label: String) {
    if (expected != actual) {
        throw AssertionError("$label: expected <$expected>, got <$actual>")
    }
}

private fun requireApprox(expected: Float, actual: Float, eps: Float, label: String) {
    if (!actual.isFinite() || abs(expected - actual) > eps) {
        throw AssertionError("$label: expected <$expected> (±$eps), got <$actual>")
    }
}

/**
 * Host-side JVM verification suite for API 34+ interactive Predictive Back (`ExactPredictiveBack`,
 * `PredictiveBackController`, `SheetPredictiveBackState`).
 */
object PredictiveBackTest {
    private const val BACK_GUARDED_ORDER_BIT: Int = 1 shl 31

    @JvmStatic
    fun main(args: Array<String>) {
        require(args.size == 1) { "Expected one engine parity file" }
        testRealEngineWireParity(File(args[0]))
        testCurvesClampingAndScrim()
        testResolveStackTargetAndExactNativeHierarchy()
        testStackFrameGeometry()
        testSheetFrameGeometry()
        testStackControllerLifecycleAndStaleSwipeFence()
        testSheetControllerLifecycleAndStaleSwipeFence()
        testOriginSurfaceClipAndDescendantHelpers()
        testMultiOutletFoldableFencingAndCommitExit()
        println("PredictiveBackTest: all 9 suites passed")
    }

    private fun entry(
        visit: Long,
        nodeId: Int,
        order: Int,
        outlet: Int = 1,
        colX: Float = 0f,
        colW: Float = 0f,
        modalGroup: Int = 0,
        column: Int = 0,
        selected: Boolean = true,
        backGuarded: Boolean = false,
        isPlaceholder: Boolean = false,
        isBackTop: Boolean = false,
        isBackIncoming: Boolean = false,
    ) = SceneEntry(
        visit = visit,
        nodeId = nodeId,
        outlet = outlet,
        colX = colX,
        colW = colW,
        order = order,
        modalGroup = modalGroup,
        column = column,
        presentation = 0,
        selected = selected,
        backGuarded = backGuarded,
        isPlaceholder = isPlaceholder,
        isBackTop = isBackTop,
        isBackIncoming = isBackIncoming,
    )

    private fun buildPushedStackScene(
        backGuarded: Boolean = false,
        reverseChildren: Boolean = false,
        homeCovered: Boolean = true,
        homeOrder: Int = 0,
        detailOrder: Int = 1,
        homeBackGuarded: Boolean = false,
    ): SceneState {
        val scene = SceneState()
        val root = SceneNode(1).apply {
            width = 412f
            height = 915f
            bgColor = 0xFFFAF8F5.toInt()
            children = intArrayOf(2)
        }
        val main = SceneNode(2).apply {
            parentId = 1
            y = 56f
            width = 412f
            height = 800f
            children = if (reverseChildren) intArrayOf(4, 3) else intArrayOf(3, 4)
        }
        val home = SceneNode(3).apply {
            parentId = 2
            width = 412f
            height = 800f
            flags = if (homeCovered) FLAG_COVERED else 0
            inert = homeCovered
        }
        val detail = SceneNode(4).apply {
            parentId = 2
            width = 412f
            height = 800f
            children = intArrayOf(5)
        }
        val field = SceneNode(5).apply {
            parentId = 4
            x = 24f
            y = 120f
            width = 364f
            height = 48f
        }
        scene.roots = intArrayOf(1)
        scene.nodes[1] = root
        scene.nodes[2] = main
        scene.nodes[3] = home
        scene.nodes[4] = detail
        scene.nodes[5] = field
        val eHome = entry(visit = 10L, nodeId = 3, order = homeOrder, backGuarded = homeBackGuarded, isBackIncoming = !backGuarded)
        val eDetail = entry(visit = 20L, nodeId = 4, order = detailOrder, backGuarded = backGuarded, isBackTop = true)
        scene.entries.add(eHome)
        scene.entries.add(eDetail)
        scene.entryByNode[3] = eHome
        scene.entryByNode[4] = eDetail
        return scene
    }

    private fun testCurvesClampingAndScrim() {
        requireApprox(0f, ExactPredictiveBack.clampProgress(Float.NaN), 1e-6f, "clamp(NaN)")
        requireApprox(0f, ExactPredictiveBack.clampProgress(Float.NEGATIVE_INFINITY), 1e-6f, "clamp(-Inf)")
        requireApprox(0f, ExactPredictiveBack.clampProgress(Float.POSITIVE_INFINITY), 1e-6f, "clamp(+Inf)")
        requireApprox(0f, ExactPredictiveBack.easeProgress(0f), 1e-6f, "ease(0)")
        requireApprox(1f, ExactPredictiveBack.easeProgress(1f), 1e-6f, "ease(1)")
        requireApprox(0f, ExactPredictiveBack.easeProgress(-0.4f), 1e-6f, "ease(-0.4)")
        requireApprox(1f, ExactPredictiveBack.easeProgress(1.8f), 1e-6f, "ease(1.8)")
        requireApprox(0f, ExactPredictiveBack.easeProgress(Float.NaN), 1e-6f, "ease(NaN)")
        val mid = ExactPredictiveBack.easeProgress(0.5f)
        requireApprox(0.875f, mid, 1e-5f, "cubic ease-out at 0.5")
        requireTrue(mid > 0.5f) { "predictive back curve must decelerate" }
        requireApprox(mid, ExactPredictiveBack.easeCancelSettle(0.5f), 1e-6f, "cancel settle curve")
    }

    private fun testResolveStackTargetAndExactNativeHierarchy() {
        // 1. Root depth 1 yields to Launcher.
        val rootOnly = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 400f; height = 800f }
            val e = entry(visit = 1L, nodeId = 1, order = 0)
            entries.add(e)
            entryByNode[1] = e
        }
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(rootOnly), "depth-1 root returns null")

        // 2. Inactive tab depth 2 does not enable preview on selected depth-1 tab.
        val inactiveDeep = SceneState().apply {
            roots = intArrayOf(1, 2, 3)
            nodes[1] = SceneNode(1).apply { width = 400f; height = 800f }
            nodes[2] = SceneNode(2).apply { width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[3] = SceneNode(3).apply { width = 400f; height = 800f; flags = FLAG_COVERED }
            entries.add(entry(visit = 1L, nodeId = 1, order = 0, selected = true))
            entries.add(entry(visit = 2L, nodeId = 2, order = 1, selected = false))
            entries.add(entry(visit = 3L, nodeId = 3, order = 2, selected = false))
        }
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(inactiveDeep), "inactive tab depth ignored")

        // 3. Depth 1 + placeholder sentinel yields to Launcher.
        val withPlaceholder = SceneState().apply {
            roots = intArrayOf(1, 2)
            nodes[1] = SceneNode(1).apply { width = 400f; height = 800f }
            nodes[2] = SceneNode(2).apply { width = 400f; height = 800f }
            entries.add(entry(visit = 1L, nodeId = 1, order = 0))
            entries.add(entry(visit = 2L, nodeId = 2, order = 1, isPlaceholder = true))
        }
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(withPlaceholder), "placeholder does not count")

        // 4. Normal depth-2 stack resolves outgoing and covered incoming.
        val normal = buildPushedStackScene()
        requireEquals(
            ExactPredictiveBack.StackTarget(
                outgoingVisit = 20L,
                outgoingNodeId = 4,
                incomingNodeIds = intArrayOf(3),
                backGuarded = false,
                singleIncomingVisit = 10L,
            ),
            ExactPredictiveBack.resolveStackTarget(normal),
            "normal depth-2 target",
        )

        // 5. Raw bit-31 BACK_GUARDED on a lower covered entry never outranks an unguarded top entry.
        val guardedLowerRaw = buildPushedStackScene(
            homeOrder = BACK_GUARDED_ORDER_BIT or 0,
            detailOrder = 1,
            homeBackGuarded = true,
            backGuarded = false,
        )
        val guardedLowerTarget = ExactPredictiveBack.resolveStackTarget(guardedLowerRaw)
        requireEquals(4, guardedLowerTarget?.outgoingNodeId, "unguarded top beats bit-31 guarded predecessor")
        requireEquals(3, guardedLowerTarget?.primaryIncomingNodeId, "guarded predecessor revealed beneath unguarded top")

        // 6. Guarded top route suppresses incoming reveal while keeping outgoing target.
        val guarded = buildPushedStackScene(backGuarded = true, detailOrder = BACK_GUARDED_ORDER_BIT or 1)
        val guardedTarget = ExactPredictiveBack.resolveStackTarget(guarded)
        requireEquals(0, guardedTarget?.primaryIncomingNodeId, "guarded route hides incoming")
        requireEquals(true, guardedTarget?.backGuarded, "guarded flag preserved")
        requireEquals(4, guardedTarget?.outgoingNodeId, "guarded outgoing node preserved")

        // 7. Reversed child order or uncovered sibling never allows incoming to draw over outgoing.
        val reversed = buildPushedStackScene(reverseChildren = true)
        requireEquals(0, ExactPredictiveBack.resolveStackTarget(reversed)?.primaryIncomingNodeId, "reversed child order skips incoming")
        val uncovered = buildPushedStackScene(homeCovered = false)
        requireEquals(0, ExactPredictiveBack.resolveStackTarget(uncovered)?.primaryIncomingNodeId, "already-visible sibling not treated as incoming")

        // 8. Tabbed exact_native split columns: col_order restarts at 0 per column, and Back pops highest column.
        //    Column 0 has depth 2 (order 0, 1; guarded bit set on col0 top), Column 1 has depth 1 (order 0).
        val tabbedSplit = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 840f; height = 600f; children = intArrayOf(10, 11, 12) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 320f; height = 600f; flags = FLAG_COVERED }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 320f; height = 600f }
            nodes[12] = SceneNode(12).apply { parentId = 1; width = 520f; height = 600f }
            val e0 = entry(visit = 1L, nodeId = 10, order = 0, colX = 0f, colW = 320f, column = 0)
            val e1 = entry(visit = 2L, nodeId = 11, order = BACK_GUARDED_ORDER_BIT or 1, colX = 0f, colW = 320f, column = 0, backGuarded = true)
            val e2 = entry(visit = 3L, nodeId = 12, order = 0, colX = 320f, colW = 520f, column = 1, isBackTop = true)
            entries.add(e0); entries.add(e1); entries.add(e2)
            entryByNode[10] = e0; entryByNode[11] = e1; entryByNode[12] = e2
        }
        val tabbedSplitTarget = ExactPredictiveBack.resolveStackTarget(tabbedSplit)
        requireEquals(12, tabbedSplitTarget?.outgoingNodeId, "higher split column (order 0) wins over deeper column 0 (order 1)")
        requireEquals(0, tabbedSplitTarget?.primaryIncomingNodeId, "col1 depth 1 never exposes col0 as incoming")
        requireEquals(false, tabbedSplitTarget?.backGuarded, "col1 unguarded state preserved")

        // Column 1 depth 2 (order 0 covered, order 1 uncovered) reveals column 1 prev.
        val splitCol1Deep = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 840f; height = 600f; children = intArrayOf(10, 11, 12) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 320f; height = 600f }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 520f; height = 600f; flags = FLAG_COVERED }
            nodes[12] = SceneNode(12).apply { parentId = 1; width = 520f; height = 600f }
            val e0 = entry(visit = 99L, nodeId = 10, order = 0, colX = 0f, colW = 320f, column = 0)
            val e1 = entry(visit = 2L, nodeId = 11, order = 0, colX = 320f, colW = 520f, column = 1, isBackIncoming = true)
            val e2 = entry(visit = 3L, nodeId = 12, order = 1, colX = 320f, colW = 520f, column = 1, isBackTop = true)
            entries.add(e0); entries.add(e1); entries.add(e2)
            entryByNode[10] = e0; entryByNode[11] = e1; entryByNode[12] = e2
        }
        val split2Target = ExactPredictiveBack.resolveStackTarget(splitCol1Deep)
        requireEquals(12, split2Target?.outgoingNodeId, "split col1 depth-2 outgoing")
        requireEquals(11, split2Target?.primaryIncomingNodeId, "split col1 depth-2 reveals col1 predecessor")

        // 9. Nested modals under exact_native: modal_order restarts at 0 per modalGroup, ranked by (modalGroup, stackOrder).
        //    gA=10 has order 0 & 1 (covered); gB=20 has order 0 (uncovered top).
        val nestedModals = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 400f; height = 800f; children = intArrayOf(10, 11, 12, 13) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[12] = SceneNode(12).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[13] = SceneNode(13).apply { parentId = 1; width = 400f; height = 800f }
            entries.add(entry(visit = 1L, nodeId = 10, order = 0, modalGroup = 0))
            entries.add(entry(visit = 9L, nodeId = 11, order = 0, modalGroup = 10))
            entries.add(entry(visit = 10L, nodeId = 12, order = 1, modalGroup = 10, isBackIncoming = true))
            entries.add(entry(visit = 19L, nodeId = 13, order = 0, modalGroup = 20, isBackTop = true))
        }
        val nestedTarget = ExactPredictiveBack.resolveStackTarget(nestedModals)
        requireEquals(13, nestedTarget?.outgoingNodeId, "newer modalGroup=20 at order=0 outranks older modalGroup=10 at order=1")
        requireEquals(12, nestedTarget?.primaryIncomingNodeId, "dismissing modalGroup=20 reveals top of modalGroup=10, not base page")

        // Two successive modal roots both at order=0 still reveal the preceding modal, not base page.
        val twoModalRoots = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 400f; height = 800f; children = intArrayOf(10, 11, 12) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[12] = SceneNode(12).apply { parentId = 1; width = 400f; height = 800f }
            entries.add(entry(visit = 1L, nodeId = 10, order = 0, modalGroup = 0))
            entries.add(entry(visit = 9L, nodeId = 11, order = 0, modalGroup = 10, isBackIncoming = true))
            entries.add(entry(visit = 19L, nodeId = 12, order = 0, modalGroup = 20, isBackTop = true))
        }
        requireEquals(11, ExactPredictiveBack.resolveStackTarget(twoModalRoots)?.primaryIncomingNodeId, "two modal roots at order=0 reveal lower modal")

        // 10. Modal over a 2-column open split reveals BOTH underlying split columns simultaneously.
        val modalOverSplit = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 840f; height = 600f; children = intArrayOf(10, 11, 12) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 320f; height = 600f; flags = FLAG_COVERED }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 520f; height = 600f; flags = FLAG_COVERED }
            nodes[12] = SceneNode(12).apply { parentId = 1; width = 840f; height = 600f }
            entries.add(entry(visit = 1L, nodeId = 10, order = BACK_GUARDED_ORDER_BIT or 0, colX = 0f, colW = 320f, column = 0, modalGroup = 0, backGuarded = true, isBackIncoming = true))
            entries.add(entry(visit = 2L, nodeId = 11, order = 0, colX = 320f, colW = 520f, column = 1, modalGroup = 0, isBackIncoming = true))
            entries.add(entry(visit = 9L, nodeId = 12, order = 0, outlet = 2, modalGroup = 10, isBackTop = true))
        }
        val modalSplitTarget = ExactPredictiveBack.resolveStackTarget(modalOverSplit)
        requireEquals(12, modalSplitTarget?.outgoingNodeId, "modal over split outgoing")
        requireTrue(
            modalSplitTarget != null &&
                modalSplitTarget.incomingNodeIds.size == 2 &&
                modalSplitTarget.containsIncoming(10) &&
                modalSplitTarget.containsIncoming(11),
        ) { "modal over 2-column split (even with cross-outlet modal) reveals both columns" }

        // Native dialog root is excluded from Activity stack preview.
        modalOverSplit.nodes[12]!!.flags = FLAG_DIALOG_ROOT
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(modalOverSplit), "dialog root excluded from Activity preview")
        requireEquals(ExactPredictiveBack.UNSET_VISIT, ExactPredictiveBack.resolveBackTopVisit(modalOverSplit), "dialog root excluded from back top visit")

        // 11. Depth-1 rooted modal (isBackTop = false) yields to Launcher without trapping Back.
        val rootedModal = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 400f; height = 800f }
            val m = entry(visit = 1L, nodeId = 1, order = 0, modalGroup = 1, isBackTop = false)
            entries.add(m); entryByNode[1] = m
        }
        requireEquals(false, rootedModal.predictiveBackEnabled(), "depth-1 rooted modal yields to Launcher")
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(rootedModal), "depth-1 rooted modal has no preview target")

        // 12. Unmounted isBackTop (nodeId == 0) never falls back to a lower mounted entry, and
        //     zero-sized top suppresses only preview while keeping the visit fence live.
        val unmountedTop = buildPushedStackScene().apply {
            entries[1] = entries[1].copy(isBackTop = false)
            entries.add(entry(visit = 30L, nodeId = 0, order = 2, isBackTop = true))
        }
        requireEquals(true, unmountedTop.predictiveBackEnabled(), "unmounted isBackTop enables Back")
        requireEquals(30L, ExactPredictiveBack.resolveBackTopVisit(unmountedTop), "unmounted isBackTop visit preserved")
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(unmountedTop), "unmounted isBackTop never falls back to lower entry")
        val cUnmounted = PredictiveBackController()
        requireEquals(false, cUnmounted.onStarted(unmountedTop, 0, 200f, reducedMotion = false, hasOpenDialog = false), "unmounted top skips preview only")
        requireTrue(cUnmounted.onInvoked() > 0L) { "unmounted top swipe still commits Back instead of dropping" }
        requireEquals(30L, cUnmounted.lastInvokedExpectedVisit, "unmounted top commits fenced to visit 30")

        val zeroHeightTop = buildPushedStackScene().apply { nodes[4]!!.height = 0f }
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(zeroHeightTop), "zero-height top skips preview")
        requireEquals(20L, ExactPredictiveBack.resolveBackTopVisit(zeroHeightTop), "zero-height top keeps visit 20")
        val cZero = PredictiveBackController()
        requireEquals(false, cZero.onStarted(zeroHeightTop, 0, 200f, reducedMotion = false, hasOpenDialog = false), "zero-height top skips preview only")
        requireTrue(cZero.onInvoked() > 0L) { "zero-height top swipe commits Back" }
        requireEquals(20L, cZero.lastInvokedExpectedVisit, "zero-height top stays fenced to visit 20")

        // 13. Duplicate isBackTop rows fail closed instead of picking an arbitrary target.
        val dupTop = buildPushedStackScene().apply {
            entries[0] = entries[0].copy(isBackTop = true)
        }
        requireEquals(ExactPredictiveBack.UNSET_VISIT, ExactPredictiveBack.resolveBackTopVisit(dupTop), "duplicate isBackTop fails closed")
        requireEquals(null, ExactPredictiveBack.resolveStackTarget(dupTop), "duplicate isBackTop returns null")
    }

    private fun testStackFrameGeometry() {
        val density = 3f
        val w = 412f * density
        val h = 915f * density

        val leftFull = ExactPredictiveBack.computeStackFrame(
            rawProgress = 1f,
            swipeEdge = ExactPredictiveBack.EDGE_LEFT,
            touchYPx = 500f,
            startTouchYPx = 400f,
            containerWidthPx = w,
            containerHeightPx = h,
            density = density,
            backGuarded = false,
        )
        requireApprox(w, leftFull.pivotXPx, 1e-3f, "left swipe pivots on right edge")
        requireApprox(h * 0.5f, leftFull.pivotYPx, 1e-3f, "vertical center pivot")
        requireApprox(0.88f, leftFull.outgoingScale, 1e-4f, "full scrub scale")
        requireApprox(-8f * density, leftFull.outgoingTxPx, 1e-3f, "8dp opposite-edge gap on left swipe")
        // Verify all 4 corners stay within [0, w] x [0, h] and card center shifts right.
        val rightEdge = leftFull.pivotXPx + leftFull.outgoingTxPx
        val leftEdge = leftFull.pivotXPx + leftFull.outgoingTxPx - w * leftFull.outgoingScale
        val centerX = (leftEdge + rightEdge) * 0.5f
        requireTrue(leftEdge > 0f && rightEdge < w) { "left swipe keeps both horizontal edges inside container" }
        requireTrue(centerX > w * 0.5f) { "left swipe shifts card center right toward finger" }
        requireTrue(leftFull.outgoingTyPx > 0f && leftFull.outgoingTyPx <= 16f * density) { "vertical follow damped and bounded" }
        requireApprox(24f * density, leftFull.cornerRadiusPx, 1e-3f, "24dp corner radius at full progress")
        requireApprox(0f, leftFull.scrimAlpha, 1e-5f, "scrim fades out at full progress")
        requireApprox(0.14f, leftFull.borderAlpha, 1e-4f, "hairline border visible")
        requireApprox(0f, leftFull.incomingTxPx, 1e-3f, "incoming reaches resting x at full progress")
        requireApprox(1f, leftFull.incomingScale, 1e-4f, "incoming reaches 1.0 scale at full progress")

        // Right-edge swipe mirrors horizontally.
        val rightFull = ExactPredictiveBack.computeStackFrame(
            rawProgress = 1f,
            swipeEdge = ExactPredictiveBack.EDGE_RIGHT,
            touchYPx = Float.NaN,
            startTouchYPx = 400f,
            containerWidthPx = w,
            containerHeightPx = h,
            density = density,
            backGuarded = false,
        )
        requireApprox(0f, rightFull.pivotXPx, 1e-3f, "right swipe pivots on left edge")
        requireApprox(8f * density, rightFull.outgoingTxPx, 1e-3f, "8dp opposite-edge gap on right swipe")
        requireApprox(0f, rightFull.outgoingTyPx, 1e-5f, "non-finite touchY produces 0 ty")

        // At progress=0 incoming starts shifted opposite the swipe direction and scrim is 0.16.
        val leftStart = ExactPredictiveBack.computeStackFrame(
            rawProgress = 0f,
            swipeEdge = ExactPredictiveBack.EDGE_LEFT,
            touchYPx = 400f,
            startTouchYPx = 400f,
            containerWidthPx = w,
            containerHeightPx = h,
            density = density,
            backGuarded = false,
        )
        requireApprox(1f, leftStart.outgoingScale, 1e-5f, "identity scale at 0")
        requireApprox(0.16f, leftStart.scrimAlpha, 1e-5f, "initial scrim alpha")
        requireApprox(-20f * density, leftStart.incomingTxPx, 1e-3f, "incoming starts shifted left for left swipe")
        requireApprox(0.97f, leftStart.incomingScale, 1e-5f, "incoming starts at 0.97 scale")

        // Guarded route applies strictly smaller shrink than unguarded and zero scrim.
        val guardedFull = ExactPredictiveBack.computeStackFrame(
            rawProgress = 1f,
            swipeEdge = ExactPredictiveBack.EDGE_LEFT,
            touchYPx = 400f,
            startTouchYPx = 400f,
            containerWidthPx = w,
            containerHeightPx = h,
            density = density,
            backGuarded = true,
        )
        requireTrue(guardedFull.outgoingScale < 1f && guardedFull.outgoingScale > leftFull.outgoingScale) {
            "guarded route applies damped resistance compared to unguarded shrink"
        }
        requireApprox(0f, guardedFull.scrimAlpha, 1e-5f, "guarded has zero scrim")
    }

    private fun testSheetFrameGeometry() {
        val density = 3f
        val w = 360f * density
        val h = 420f * density

        val bottom = ExactDialogHost.computeSheetFrame(
            rawProgress = 1f,
            swipeEdge = ExactPredictiveBack.EDGE_LEFT,
            cardWidthPx = w,
            cardHeightPx = h,
            density = density,
            centered = false,
        )
        requireApprox(w * 0.5f, bottom.pivotXPx, 1e-3f, "bottom sheet pivotX")
        requireApprox(h, bottom.pivotYPx, 1e-3f, "bottom sheet pivotY at bottom edge")
        requireApprox(0.96f, bottom.scaleX, 1e-4f, "bottom sheet scaleX")
        requireApprox(0.92f, bottom.scaleY, 1e-4f, "bottom sheet scaleY")
        requireApprox(0f, bottom.txPx, 1e-5f, "bottom sheet tx")
        requireApprox(48f * density, bottom.tyPx, 1e-3f, "bottom sheet downward shift")
        requireApprox(0.45f * 0.65f, bottom.dimAmount, 1e-4f, "bottom sheet reduced dim")

        val centered = ExactDialogHost.computeSheetFrame(
            rawProgress = 1f,
            swipeEdge = ExactPredictiveBack.EDGE_RIGHT,
            cardWidthPx = w,
            cardHeightPx = h,
            density = density,
            centered = true,
        )
        requireApprox(w * 0.5f, centered.pivotXPx, 1e-3f, "centered modal pivotX")
        requireApprox(h * 0.5f, centered.pivotYPx, 1e-3f, "centered modal pivotY")
        requireApprox(0.92f, centered.scaleX, 1e-4f, "centered modal scaleX")
        requireApprox(0.92f, centered.scaleY, 1e-4f, "centered modal scaleY")
        requireTrue(centered.txPx < 0f) { "centered modal right-edge swipe nudges left" }
        requireApprox(0f, centered.tyPx, 1e-5f, "centered modal ty")
    }

    private fun testStackControllerLifecycleAndStaleSwipeFence() {
        val scene = buildPushedStackScene()
        val ctrl = PredictiveBackController()

        // Suppressed under reduced motion or open dialog; direct invoke still succeeds (> 0L).
        requireEquals(false, ctrl.onStarted(scene, 0, 200f, reducedMotion = true, hasOpenDialog = false), "reduced motion skips")
        requireEquals(false, ctrl.isActive, "idle under reduced motion")
        val rmInitTok = ctrl.onInvoked()
        requireTrue(rmInitTok > 0L) { "reduced-motion invoke still dispatches Native.back" }
        ctrl.onCommitSettled(rmInitTok, scene, hasOpenDialog = false, nowMs = 900L)
        // Open-dialog onStarted fences releasing the gesture so it cannot fire unqualified Activity Back.
        requireEquals(false, ctrl.onStarted(scene, 0, 200f, reducedMotion = false, hasOpenDialog = true), "open dialog skips")
        requireEquals(0L, ctrl.onInvoked(), "releasing swipe begun while dialog open is fenced")

        // NaN progress clamps to 0 so cancel does not schedule a wasted 180 ms settle.
        requireEquals(true, ctrl.onStarted(scene, 0, 300f, reducedMotion = false, hasOpenDialog = false), "starts on pushed stack")
        requireEquals(true, ctrl.onProgressed(Float.NaN, 0, 300f), "NaN progress handled")
        requireApprox(0f, ctrl.progress, 1e-6f, "NaN progress stored as 0")
        requireEquals(false, ctrl.onCancelled(1000L), "zero-progress cancel returns immediately without settle")

        // Normal start -> scrub -> cancel -> 180ms settle -> idle.
        requireEquals(true, ctrl.onStarted(scene, 0, 300f, reducedMotion = false, hasOpenDialog = false), "restart")
        requireTrue(ctrl.isBypassCacheNode(1) && ctrl.isBypassCacheNode(2) && ctrl.isBypassCacheNode(3) && ctrl.isBypassCacheNode(4)) {
            "ancestors and targets bypass RenderNode cache"
        }
        requireEquals(false, ctrl.isBypassCacheNode(5), "descendants inside route still use RenderNode cache")
        requireEquals(true, ctrl.onProgressed(0.6f, 0, 360f), "progress accepted")
        requireEquals(true, ctrl.onCancelled(1000L), "cancel begins settle")
        requireEquals(ExactPredictiveBack.Phase.SETTLING_CANCEL, ctrl.phase, "settling cancel phase")
        requireEquals(true, ctrl.stepCancel(1090L), "halfway through 180ms settle")
        requireTrue(ctrl.progress in 0.001f..0.59f) { "progress decays smoothly during settle" }
        requireEquals(false, ctrl.stepCancel(1180L), "settle finishes at 180ms")
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "returns to IDLE")

        // Stale-swipe fence: async push mid-gesture invalidates active swipe so releasing returns 0L.
        requireEquals(true, ctrl.onStarted(scene, 0, 300f, reducedMotion = false, hasOpenDialog = false), "start before async push")
        ctrl.onProgressed(0.5f, 0, 320f)
        val pushedAnother = buildPushedStackScene().apply {
            val third = SceneNode(6).apply { parentId = 2; width = 412f; height = 800f }
            nodes[4]!!.flags = FLAG_COVERED
            nodes[6] = third
            nodes[2]!!.children = intArrayOf(3, 4, 6)
            val eThird = entry(visit = 30L, nodeId = 6, order = 2, isBackTop = true)
            entries[0] = entries[0].copy(isBackIncoming = false)
            entries[1] = entries[1].copy(isBackTop = false, isBackIncoming = true)
            entryByNode[3] = entries[0]
            entryByNode[4] = entries[1]
            entries.add(eThird)
            entryByNode[6] = eThird
        }
        requireEquals(true, ctrl.onSceneUpdated(pushedAnother, hasOpenDialog = false), "async push clears preview")
        requireEquals(0L, ctrl.onInvoked(), "releasing invalidated swipe returns 0L to fence out Native.back")
        val directTok = ctrl.onInvoked()
        requireTrue(directTok > 0L) { "subsequent direct Back invocation (3-button / keyboard) is not fenced" }
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "direct Back enters COMMITTING fence")
        requireEquals(0L, ctrl.onInvoked(), "duplicate direct Back blocked while COMMITTING")
        ctrl.onCommitSettled(directTok, pushedAnother, hasOpenDialog = false, nowMs = 1500L)
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "direct Back settles back to IDLE")

        // Commit handshake Case A: normal pop clears preview on scene update without snap-back.
        requireEquals(true, ctrl.onStarted(scene, 0, 300f, reducedMotion = false, hasOpenDialog = false), "start for pop")
        ctrl.onProgressed(0.75f, 0, 320f)
        val tok1 = ctrl.onInvoked()
        requireTrue(tok1 > 0L) { "valid commit returns positive token" }
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "holds preview while committing")
        val popped = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = scene.nodes[1]!!
            nodes[2] = scene.nodes[2]!!
            nodes[3] = SceneNode(3).apply { parentId = 2; width = 412f; height = 800f }
            val eHome = entry(visit = 10L, nodeId = 3, order = 0)
            entries.add(eHome)
            entryByNode[3] = eHome
        }
        requireEquals(true, ctrl.onSceneUpdated(popped, hasOpenDialog = false), "popped scene clears committing preview")
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "idle after pop")
        requireEquals(false, ctrl.onCommitSettled(tok1, popped, hasOpenDialog = false, nowMs = 2000L), "commit settle no-op after pop")

        // Commit handshake Case B: guarded route refuses pop -> commit settle smoothly returns to identity.
        val guardedScene = buildPushedStackScene(backGuarded = true)
        requireEquals(true, ctrl.onStarted(guardedScene, 0, 300f, reducedMotion = false, hasOpenDialog = false), "start guarded")
        ctrl.onProgressed(0.8f, 0, 340f)
        val tok2 = ctrl.onInvoked()
        requireEquals(false, ctrl.onSceneUpdated(guardedScene, hasOpenDialog = false), "same visit keeps committing")
        requireEquals(false, ctrl.onCommitSettled(tok1, guardedScene, hasOpenDialog = false, nowMs = 3000L), "stale token ignored")
        requireEquals(true, ctrl.onCommitSettled(tok2, guardedScene, hasOpenDialog = false, nowMs = 3000L), "refused pop starts settle")
        requireEquals(false, ctrl.stepCancel(3180L), "finishes settle after refused commit")
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "idle after refused settle")

        // Dialog opening mid-gesture clears active preview and fences swipe release.
        requireEquals(true, ctrl.onStarted(scene, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start before dialog")
        ctrl.onProgressed(0.4f, 0, 220f)
        requireEquals(true, ctrl.onSceneUpdated(scene, hasOpenDialog = true), "dialog opening clears preview")
        requireEquals(0L, ctrl.onInvoked(), "swipe release fenced after dialog opened mid-gesture")
    }

    private fun testSheetControllerLifecycleAndStaleSwipeFence() {
        val state = SheetPredictiveBackState()
        requireEquals(false, state.onStarted(0, reducedMotion = false, dismissable = false), "closedby=none skips")
        requireEquals(false, state.onStarted(0, reducedMotion = true, dismissable = true), "reduced motion skips")

        // NaN progress does not schedule a wasted settle.
        requireEquals(true, state.onStarted(1, reducedMotion = false, dismissable = true), "sheet scrub starts")
        state.onProgressed(Float.NaN, 1)
        requireEquals(false, state.onCancelled(500L), "sheet NaN cancel skips settle")

        // Normal cancel settle.
        requireEquals(true, state.onStarted(1, reducedMotion = false, dismissable = true), "sheet scrub 2")
        requireEquals(true, state.onProgressed(0.7f, 1), "sheet scrub progresses")
        requireEquals(true, state.onCancelled(500L), "sheet cancel settles")
        requireEquals(true, state.stepCancel(580L), "sheet mid-settle")
        requireEquals(false, state.stepCancel(680L), "sheet settle completes")
        requireEquals(false, state.isActive, "sheet returns to idle")

        // Mid-gesture closedby revocation invalidates swipe release.
        requireEquals(true, state.onStarted(0, reducedMotion = false, dismissable = true), "sheet start 3")
        state.onProgressed(0.5f, 0)
        state.invalidateActiveSwipe()
        requireEquals(0L, state.onInvoked(), "invalidated sheet swipe returns 0L")

        // Refused dismissal (cancel + preventDefault) smoothly settles back.
        requireEquals(true, state.onStarted(0, reducedMotion = false, dismissable = true), "sheet start 4")
        state.onProgressed(0.85f, 0)
        val tok = state.onInvoked()
        requireTrue(tok > 0L) { "sheet commit returns positive token" }
        requireEquals(false, state.onDismissRefused(tok - 1, 1000L), "stale sheet token ignored")
        requireEquals(true, state.onDismissRefused(tok, 1000L), "preventDefault refusal starts settle")
        requireEquals(false, state.stepCancel(1180L), "sheet refusal settle ends")
        requireEquals(SheetPredictiveBackState.Phase.IDLE, state.phase, "sheet idle")

        // Reduced-motion sheet gesture still tracks revocation across dismissable -> none -> dismissable.
        requireEquals(false, state.onStarted(0, reducedMotion = true, dismissable = true), "sheet rm start")
        state.invalidateActiveSwipe()
        requireEquals(0L, state.onInvoked(), "revoked reduced-motion sheet swipe stays fenced")
        val directTok = state.onInvoked()
        requireTrue(directTok > 0L) { "subsequent direct sheet Back succeeds" }
        requireEquals(SheetPredictiveBackState.Phase.COMMITTING, state.phase, "direct sheet Back enters COMMITTING")
        requireEquals(false, state.onDismissRefused(directTok, 1190L), "direct sheet refusal settles immediately")

        // Quick second gesture during COMMITTING (both cancel and invoke) preserves COMMITTING,
        // never dispatches duplicate dismissDialog, and commit safety timeout is token-fenced.
        requireEquals(true, state.onStarted(0, reducedMotion = false, dismissable = true), "sheet start commit")
        state.onProgressed(0.75f, 0)
        val commitTok = state.onInvoked()
        requireTrue(commitTok > 0L) { "sheet commit ok" }
        requireEquals(SheetPredictiveBackState.Phase.COMMITTING, state.phase, "sheet committing")
        requireEquals(false, state.onStarted(0, reducedMotion = false, dismissable = true), "second gesture during sheet committing fenced")
        requireEquals(false, state.onCancelled(1200L), "cancelling second gesture preserves COMMITTING")
        requireEquals(SheetPredictiveBackState.Phase.COMMITTING, state.phase, "still COMMITTING after second cancel")
        requireEquals(false, state.onStarted(0, reducedMotion = false, dismissable = true), "third gesture during sheet committing fenced")
        requireEquals(0L, state.onInvoked(), "invoking second gesture during COMMITTING returns 0L (no duplicate dismiss)")
        requireEquals(commitTok, state.commitToken, "commitToken unchanged by fenced second invoke")
        requireEquals(SheetPredictiveBackState.Phase.COMMITTING, state.phase, "still COMMITTING after fenced invoke")
        requireEquals(false, state.onCommitTimeout(commitTok - 1), "stale sheet timeout ignored")
        requireEquals(true, state.onCommitTimeout(commitTok), "live sheet commit timeout clears COMMITTING")
        requireEquals(SheetPredictiveBackState.Phase.IDLE, state.phase, "sheet idle after timeout")
    }

    private fun testOriginSurfaceClipAndDescendantHelpers() {
        val scene = buildPushedStackScene()
        // Add a scrollable wrapper with scrollY=14dp and split colX=320dp on detail.
        scene.nodes[2]!!.apply {
            flags = FLAG_SCROLLS
            contentHeight = 2000f
            scrollY = 14f
        }
        val splitDetail = entry(visit = 20L, nodeId = 4, order = 1, colX = 320f, colW = 500f, column = 1)
        scene.entryByNode[4] = splitDetail

        val packed = ExactPredictiveBack.absOriginPx(scene, 4, density = 2f)
        requireApprox(320f * 2f, ExactPredictiveBack.unpackOriginX(packed), 1e-3f, "origin X includes split colX")
        requireApprox((56f - 14f) * 2f, ExactPredictiveBack.unpackOriginY(packed), 1e-3f, "origin Y subtracts parent scrollY")

        requireEquals(
            0xFFFAF8F5.toInt(),
            ExactPredictiveBack.resolveCardSurfaceColor(scene, 4, isDarkMode = false),
            "inherits opaque ancestor surface color",
        )
        scene.nodes[6] = SceneNode(6).apply {
            parentId = 3
            width = 412f
            height = 800f
            bgColor = 0xFFF1F5F9.toInt()
        }
        scene.nodes[3]!!.children = intArrayOf(6)
        requireEquals(
            0xFFF1F5F9.toInt(),
            ExactPredictiveBack.resolveCardSurfaceColor(scene, 3, isDarkMode = false),
            "prefers full-bleed opaque direct child surface color",
        )
        scene.nodes[1]!!.bgColor = 0
        requireEquals(
            ExactPredictiveBack.SURFACE_DARK,
            ExactPredictiveBack.resolveCardSurfaceColor(scene, 4, isDarkMode = true),
            "falls back to dark surface when ancestors transparent",
        )
        requireEquals(
            ExactPredictiveBack.SURFACE_LIGHT,
            ExactPredictiveBack.resolveCardSurfaceColor(scene, 4, isDarkMode = false),
            "falls back to light surface when ancestors transparent",
        )

        // Field clipping inside a scrollable container within outgoing route.
        val clipScene = buildPushedStackScene()
        val scroller = SceneNode(7).apply {
            parentId = 4
            y = 100f
            width = 412f
            height = 300f
            flags = FLAG_SCROLLS
            contentHeight = 1000f
            scrollY = 20f
            children = intArrayOf(5)
        }
        clipScene.nodes[4]!!.children = intArrayOf(7)
        clipScene.nodes[7] = scroller
        clipScene.nodes[5]!!.apply {
            parentId = 7
            x = 20f
            y = 10f // scrolled 10dp above scroller top (scrollY = 20dp -> visible top is 10dp into field)
            width = 300f
            height = 40f
        }
        val outClip = IntArray(4)
        // At density=2: scroller top is (56 + 100) * 2 = 312px; field top is (56 + 100 + 10 - 20) * 2 = 292px.
        val clipped = ExactPredictiveBack.computeLocalFieldClip(
            scene = clipScene,
            fieldNodeId = 5,
            outgoingRootId = 4,
            fieldLeftPx = 40,
            fieldTopPx = 292,
            fieldWidthPx = 600,
            fieldHeightPx = 80,
            density = 2f,
            outClip = outClip,
        )
        requireEquals(true, clipped, "partially scrolled field reports local clip")
        requireEquals(0, outClip[0], "clip left")
        requireEquals(20, outClip[1], "clip top trims 20px scrolled above scroller")
        requireEquals(600, outClip[2], "clip right")
        requireEquals(80, outClip[3], "clip bottom")

        // Unclipped field inside scroller returns false.
        val notClipped = ExactPredictiveBack.computeLocalFieldClip(
            scene = clipScene,
            fieldNodeId = 5,
            outgoingRootId = 4,
            fieldLeftPx = 40,
            fieldTopPx = 360,
            fieldWidthPx = 600,
            fieldHeightPx = 80,
            density = 2f,
            outClip = outClip,
        )
        requireEquals(false, notClipped, "fully visible field needs no clip")

        requireEquals(true, ExactPredictiveBack.isDescendantOrSelf(scene, 4, 4), "self matches")
        requireEquals(true, ExactPredictiveBack.isDescendantOrSelf(scene, 5, 4), "child matches outgoing ancestor")
        requireEquals(false, ExactPredictiveBack.isDescendantOrSelf(scene, 3, 4), "sibling does not match outgoing")
        requireEquals(false, ExactPredictiveBack.isDescendantOrSelf(scene, 1, 4), "parent does not match outgoing")
    }

    private fun testMultiOutletFoldableFencingAndCommitExit() {
        // 1. Multi-outlet modal dismissal reveals base partitions in EVERY outlet simultaneously.
        val multiOutlet = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 800f; height = 800f; children = intArrayOf(10, 20, 30) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[20] = SceneNode(20).apply { parentId = 1; x = 400f; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[30] = SceneNode(30).apply { parentId = 1; width = 800f; height = 800f }
            val a = entry(visit = 1L, nodeId = 10, order = 0, outlet = 1, column = 0, isBackIncoming = true)
            val b = entry(visit = 2L, nodeId = 20, order = 0, outlet = 2, column = 0, isBackIncoming = true)
            val m = entry(visit = 3L, nodeId = 30, order = 0, outlet = 1, modalGroup = 4, isBackTop = true)
            entries.add(a); entries.add(b); entries.add(m)
            entryByNode[10] = a; entryByNode[20] = b; entryByNode[30] = m
        }
        val multiTarget = ExactPredictiveBack.resolveStackTarget(multiOutlet)
        requireTrue(multiTarget != null) { "multi-outlet modal target resolves" }
        requireEquals(30, multiTarget!!.outgoingNodeId, "modal outgoing")
        requireTrue(multiTarget.containsIncoming(10) && multiTarget.containsIncoming(20)) {
            "modal dismissal reveals base routes in both outlet 1 and outlet 2"
        }

        // 2. 3-column foldable split with hidden column 0 (colW == 0) excludes col 0 beneath modal.
        val foldable = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 900f; height = 800f; children = intArrayOf(10, 11, 12, 20) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 900f; height = 800f; flags = FLAG_COVERED }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 440f; height = 800f; flags = FLAG_COVERED }
            nodes[12] = SceneNode(12).apply { parentId = 1; width = 440f; height = 800f; flags = FLAG_COVERED }
            nodes[20] = SceneNode(20).apply { parentId = 1; width = 900f; height = 800f }
            val c0 = entry(visit = 1L, nodeId = 10, order = 0, outlet = 1, colX = 0f, colW = 0f, column = 0)
            val c1 = entry(visit = 2L, nodeId = 11, order = 0, outlet = 1, colX = 0f, colW = 440f, column = 1, isBackIncoming = true)
            val c2 = entry(visit = 3L, nodeId = 12, order = 0, outlet = 1, colX = 460f, colW = 440f, column = 2, isBackIncoming = true)
            val mod = entry(visit = 4L, nodeId = 20, order = 0, outlet = 1, modalGroup = 5, isBackTop = true)
            entries.add(c0); entries.add(c1); entries.add(c2); entries.add(mod)
            entryByNode[10] = c0; entryByNode[11] = c1; entryByNode[12] = c2; entryByNode[20] = mod
        }
        val foldTarget = ExactPredictiveBack.resolveStackTarget(foldable)!!
        requireEquals(false, foldTarget.containsIncoming(10), "hidden foldable col 0 excluded beneath modal")
        requireTrue(foldTarget.containsIncoming(11) && foldTarget.containsIncoming(12)) {
            "visible foldable columns 1 and 2 both revealed beneath modal"
        }

        // 3. Non-modal column > 0 with colW == 0 never reveals a covered entry in a lower column.
        val colZeroWidth = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 412f; height = 800f; children = intArrayOf(10, 11) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 412f; height = 800f; flags = FLAG_COVERED }
            nodes[11] = SceneNode(11).apply { parentId = 1; width = 412f; height = 800f }
            val c0 = entry(visit = 1L, nodeId = 10, order = 0, outlet = 1, colW = 0f, column = 0)
            val c1 = entry(visit = 2L, nodeId = 11, order = 1, outlet = 1, colW = 0f, column = 1, isBackTop = true)
            entries.add(c0); entries.add(c1)
            entryByNode[10] = c0; entryByNode[11] = c1
        }
        val colTarget = ExactPredictiveBack.resolveStackTarget(colZeroWidth)!!
        requireEquals(0, colTarget.incomingNodeIds.size, "column 1 must not reveal column 0 even when colW == 0")

        // 4. Reduced-motion / render-conflict swipe retains expectedVisit and fences mid-swipe push.
        val scene = buildPushedStackScene()
        val ctrl = PredictiveBackController()
        requireEquals(false, ctrl.onStarted(scene, 0, 200f, reducedMotion = true, hasOpenDialog = false), "reduced motion skips visual")
        val rmTok = ctrl.onInvoked()
        requireTrue(rmTok > 0L) { "reduced-motion swipe still commits" }
        requireEquals(20L, ctrl.lastInvokedExpectedVisit, "reduced-motion swipe carries visit fence to owner")
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "reduced-motion commit holds COMMITTING fence")
        requireEquals(0L, ctrl.onInvoked(), "duplicate Back refused during reduced-motion COMMITTING")
        ctrl.onCommitSettled(rmTok, scene, hasOpenDialog = false, nowMs = 3000L)
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "reduced-motion commit settles to IDLE")

        // Mid-swipe push under reduced motion invalidates the invisible swipe.
        requireEquals(false, ctrl.onStarted(scene, 0, 200f, reducedMotion = true, hasOpenDialog = false), "start rm 2")
        val pushedC = buildPushedStackScene().apply {
            nodes[4]!!.flags = FLAG_COVERED
            nodes[6] = SceneNode(6).apply { parentId = 2; width = 412f; height = 800f }
            nodes[2]!!.children = intArrayOf(3, 4, 6)
            entries[0] = entries[0].copy(isBackIncoming = false)
            entries[1] = entries[1].copy(isBackTop = false, isBackIncoming = true)
            entryByNode[3] = entries[0]
            entryByNode[4] = entries[1]
            val eC = entry(visit = 30L, nodeId = 6, order = 2, isBackTop = true)
            entries.add(eC); entryByNode[6] = eC
        }
        ctrl.onSceneUpdated(pushedC, hasOpenDialog = false)
        requireEquals(0L, ctrl.onInvoked(), "invisible reduced-motion swipe invalidated by async push")

        // 5. Render-conflict visual drop preserves expectedVisit and COMMITTING fence.
        requireEquals(true, ctrl.onStarted(scene, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start conflict")
        ctrl.suppressVisualPreviewKeepSwipe()
        requireEquals(false, ctrl.isActive, "visual preview cleared")
        val conflictTok = ctrl.onInvoked()
        requireTrue(conflictTok > 0L) { "conflict swipe commits with fence" }
        requireEquals(20L, ctrl.lastInvokedExpectedVisit, "conflict swipe keeps visit 20 fence")
        ctrl.onCommitSettled(conflictTok, scene, hasOpenDialog = false, nowMs = 3100L)

        // Render conflict during COMMITTING drops visual preview WITHOUT releasing the commit fence,
        // and preserves a queued second swipe across unrelated deltas until the first pop lands.
        requireEquals(true, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start for commit conflict")
        ctrl.onProgressed(0.7f, 0, 220f)
        val commitConflictTok = ctrl.onInvoked()
        requireTrue(commitConflictTok > 0L) { "commit issued" }
        requireEquals(false, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "queue second swipe before suppression")
        ctrl.suppressVisualPreviewKeepSwipe()
        requireEquals(false, ctrl.isActive, "visual preview dropped during COMMITTING")
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "COMMITTING phase preserved after visual suppression")
        // Unrelated delta with pushedC still on top must NOT invalidate the queued second swipe.
        ctrl.onSceneUpdated(pushedC, hasOpenDialog = false)
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "unrelated delta keeps targetless COMMITTING")
        // Once the first pop lands on scene (visit 20), releasing the queued second swipe commits visit 20.
        ctrl.onSceneUpdated(scene, hasOpenDialog = false)
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "popped visit clears targetless COMMITTING")
        val queuedAfterSuppressTok = ctrl.onInvoked()
        requireTrue(queuedAfterSuppressTok > 0L) { "queued second swipe survives targetless COMMITTING unrelated delta" }
        requireEquals(20L, ctrl.lastInvokedExpectedVisit, "queued second swipe stays fenced to successor 20")
        requireEquals(0L, ctrl.onInvoked(), "direct Back stays blocked during targetless COMMITTING")
        ctrl.onCommitSettled(queuedAfterSuppressTok, scene, hasOpenDialog = false, nowMs = 3200L)
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "commit fence releases on settlement")

        // 6. Quick second swipe during COMMITTING fences to the known successor visit (not unqualified!).
        requireEquals(true, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start first swipe")
        ctrl.onProgressed(0.7f, 0, 220f)
        val firstTok = ctrl.onInvoked()
        requireTrue(firstTok > 0L) { "first commit ok" }
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "committing")
        requireEquals(false, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "second swipe during committing keeps freeze")
        ctrl.onSceneUpdated(scene, hasOpenDialog = false) // first pop lands on visit 20
        val secondTok = ctrl.onInvoked()
        requireTrue(secondTok > 0L) { "quick second swipe commits once successor visit 20 lands" }
        requireEquals(20L, ctrl.lastInvokedExpectedVisit, "second swipe stays visit-fenced to successor 20")
        ctrl.onCommitSettled(secondTok, scene, hasOpenDialog = false, nowMs = 3300L)

        // 6b. Second swipe released BEFORE first pop's delta arrives: stale first-commit target
        //     must NOT prematurely release COMMITTING protection when B's delta (or an unrelated
        //     C delta) arrives; COMMITTING holds until B actually pops (A lands) or settles.
        val homeOnlyScene = buildPushedStackScene().apply {
            val eHome = entry(visit = 10L, nodeId = 3, order = 0, isBackTop = false)
            entries.clear()
            entries.add(eHome)
            entryByNode.clear()
            entryByNode[3] = eHome
            nodes[3]!!.flags = 0
            nodes.remove(4)
            nodes[2]!!.children = intArrayOf(3)
        }
        requireEquals(true, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "6b start C swipe")
        ctrl.onProgressed(0.7f, 0, 220f)
        val cTok = ctrl.onInvoked()
        requireTrue(cTok > 0L) { "6b commit C" }
        requireEquals(false, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "6b start queued B swipe")
        // Release second swipe BEFORE B's delta arrives!
        val bTok = ctrl.onInvoked()
        requireTrue(bTok > cTok) { "6b queued B swipe releases before C delta" }
        requireEquals(20L, ctrl.lastInvokedExpectedVisit, "6b B swipe fenced to 20")
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "6b still COMMITTING")
        // Unrelated delta while still on C must keep COMMITTING active.
        ctrl.onSceneUpdated(pushedC, hasOpenDialog = false)
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "6b unrelated C delta keeps COMMITTING")
        requireEquals(0L, ctrl.onInvoked(), "6b duplicate direct Back blocked while still on C")
        // First pop's delta lands on B (visit 20): COMMITTING must STILL stay active for B!
        ctrl.onSceneUpdated(scene, hasOpenDialog = false)
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "6b B delta must NOT release B's COMMITTING protection")
        requireEquals(0L, ctrl.onInvoked(), "6b duplicate direct Back blocked while B's commit is pending")
        // Second pop's delta lands on A (visit 10, backTopVisit == -1): COMMITTING now releases cleanly.
        ctrl.onSceneUpdated(homeOnlyScene, hasOpenDialog = false)
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "6b A delta releases B's COMMITTING cleanly")

        // 6c. Temporary loss of drawable geometry during visual COMMITTING keeps COMMITTING active.
        requireEquals(true, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "6c start C swipe")
        ctrl.onProgressed(0.6f, 0, 220f)
        val geomTok = ctrl.onInvoked()
        requireTrue(geomTok > 0L) { "6c commit C" }
        pushedC.nodes[6]!!.height = 0f
        try {
            ctrl.onSceneUpdated(pushedC, hasOpenDialog = false)
        } finally {
            pushedC.nodes[6]!!.height = 800f
        }
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, ctrl.phase, "6c collapsed outgoing height preserves COMMITTING")
        requireEquals(null, ctrl.target, "6c visual preview dropped cleanly")
        requireEquals(0L, ctrl.onInvoked(), "6c duplicate direct Back blocked while collapsed C commits")
        ctrl.onCommitSettled(geomTok, scene, hasOpenDialog = false, nowMs = 3350L)
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "6c settles cleanly")

        // Quick second swipe is fenced if a dialog opens before release.
        requireEquals(true, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start first swipe 2")
        ctrl.onProgressed(0.7f, 0, 220f)
        requireTrue(ctrl.onInvoked() > 0L) { "commit 1" }
        requireEquals(false, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "queued second swipe")
        ctrl.onSceneUpdated(scene, hasOpenDialog = true) // dialog opened before release
        requireEquals(0L, ctrl.onInvoked(), "queued second swipe refused after dialog opened")

        // Valid visit 0 is preserved as a real visit (not confused with UNSET_VISIT = -1L).
        val zeroVisitScene = buildPushedStackScene().apply {
            val eTop = entry(visit = 0L, nodeId = 4, order = 1, isBackTop = true)
            entries[1] = eTop
            entryByNode[4] = eTop
        }
        requireEquals(true, ctrl.onStarted(zeroVisitScene, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start visit 0")
        requireTrue(ctrl.onInvoked() > 0L) { "commit visit 0" }
        requireEquals(0L, ctrl.lastInvokedExpectedVisit, "visit 0 is fenced as 0L, distinct from UNSET_VISIT (-1L)")
        ctrl.resetImmediate()

        // 7. 500ms commit safety timeout clears COMMITTING visuals without turning a held second swipe
        //    into an unfenced direct Back (UNSET_VISIT), and ignores stale tokens.
        requireEquals(true, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "start for timeout")
        ctrl.onProgressed(0.7f, 0, 220f)
        val timeoutTok = ctrl.onInvoked()
        requireTrue(timeoutTok > 0L) { "commit for timeout" }
        requireEquals(false, ctrl.onStarted(pushedC, 0, 200f, reducedMotion = false, hasOpenDialog = false), "second swipe held past 500ms")
        requireEquals(false, ctrl.onCommitTimeout(timeoutTok - 1), "stale timeout token ignored")
        requireEquals(true, ctrl.onCommitTimeout(timeoutTok), "live commit timeout exits COMMITTING")
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "visual preview cleared on timeout")
        requireEquals(0L, ctrl.onInvoked(), "held second swipe stays fenced (returns 0L, never UNSET_VISIT)")
        val direct3BtnTok = ctrl.onInvoked()
        requireTrue(direct3BtnTok > 0L) { "subsequent direct 3-button Back succeeds" }
        requireEquals(ExactPredictiveBack.UNSET_VISIT, ctrl.lastInvokedExpectedVisit, "direct 3-button Back uses UNSET_VISIT (-1L)")
        ctrl.onCommitSettled(direct3BtnTok, pushedC, hasOpenDialog = false, nowMs = 3400L)

        // 8. Smooth 120ms SETTLING_COMMIT survives depth-2 -> depth-1 callback unregister!
        requireEquals(true, ctrl.onStarted(scene, 0, 250f, reducedMotion = false, hasOpenDialog = false), "start for commit exit")
        ctrl.onProgressed(0.65f, 0, 260f)
        requireTrue(ctrl.onInvoked() > 0L) { "commit" }
        val popped = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = scene.nodes[1]!!
            nodes[2] = scene.nodes[2]!!
            nodes[3] = SceneNode(3).apply { parentId = 2; width = 412f; height = 800f }
            val eHome = entry(visit = 10L, nodeId = 3, order = 0)
            entries.add(eHome); entryByNode[3] = eHome
        }
        requireEquals(true, ctrl.onSceneUpdated(popped, hasOpenDialog = false, nowMs = 5000L), "pop enters commit exit")
        requireEquals(ExactPredictiveBack.Phase.SETTLING_COMMIT, ctrl.phase, "SETTLING_COMMIT active")
        ctrl.onCallbackUnregistered() // depth-2 -> depth-1 unregisters callback immediately after onSceneUpdated
        requireEquals(ExactPredictiveBack.Phase.SETTLING_COMMIT, ctrl.phase, "depth-2->1 unregister preserves SETTLING_COMMIT")
        requireEquals(0, ctrl.outgoingNodeId, "outgoing node cleared during commit exit")
        requireEquals(true, ctrl.isIncomingNode(3), "incoming route eases to identity")
        requireEquals(true, ctrl.stepAnimation(5060L), "midway through 120ms commit exit")
        val midExitFrame = ctrl.currentFrame(412f, 800f, 2f)!!
        requireTrue(midExitFrame.incomingScale in 0.97f..1.0f && midExitFrame.scrimAlpha >= 0f) {
            "commit exit eases incoming route smoothly toward identity"
        }
        requireEquals(false, ctrl.stepAnimation(5120L), "commit exit finishes at 120ms")
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "returns to IDLE after commit exit")

        // SETTLING_COMMIT skips when incoming route hosts a native EditText overlay.
        val poppedWithField = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = scene.nodes[1]!!
            nodes[2] = scene.nodes[2]!!
            nodes[3] = SceneNode(3).apply { parentId = 2; width = 412f; height = 800f; children = intArrayOf(9) }
            nodes[9] = SceneNode(9).apply { parentId = 3; width = 200f; height = 44f; flags = FLAG_EDITABLE }
            editableIds.add(9)
            val eHome = entry(visit = 10L, nodeId = 3, order = 0)
            entries.add(eHome); entryByNode[3] = eHome
        }
        requireEquals(true, ctrl.onStarted(scene, 0, 250f, reducedMotion = false, hasOpenDialog = false), "start for editable pop")
        ctrl.onProgressed(0.65f, 0, 260f)
        requireTrue(ctrl.onInvoked() > 0L) { "commit editable pop" }
        requireEquals(true, ctrl.onSceneUpdated(poppedWithField, hasOpenDialog = false, nowMs = 6000L), "editable incoming skips commit exit")
        requireEquals(ExactPredictiveBack.Phase.IDLE, ctrl.phase, "IDLE immediately when incoming has EditText")

        // SETTLING_COMMIT drops a newly covered split pane on subsequent delta instead of keeping it exempt.
        val splitModalStart = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 800f; height = 800f; children = intArrayOf(10, 20, 30) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[20] = SceneNode(20).apply { parentId = 1; x = 400f; width = 400f; height = 800f; flags = FLAG_COVERED }
            nodes[30] = SceneNode(30).apply { parentId = 1; width = 800f; height = 800f }
            val a = entry(visit = 1L, nodeId = 10, order = 0, colX = 0f, colW = 400f, column = 0, isBackIncoming = true)
            val b = entry(visit = 2L, nodeId = 20, order = 0, colX = 400f, colW = 400f, column = 1, isBackIncoming = true)
            val m = entry(visit = 3L, nodeId = 30, order = 0, modalGroup = 4, isBackTop = true)
            entries.add(a); entries.add(b); entries.add(m)
            entryByNode[10] = a; entryByNode[20] = b; entryByNode[30] = m
        }
        requireEquals(true, ctrl.onStarted(splitModalStart, 0, 250f, reducedMotion = false, hasOpenDialog = false), "start split modal")
        ctrl.onProgressed(0.6f, 0, 250f)
        requireTrue(ctrl.onInvoked() > 0L) { "commit split modal" }
        val splitUncovered = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 800f; height = 800f; children = intArrayOf(10, 20) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 400f; height = 800f }
            nodes[20] = SceneNode(20).apply { parentId = 1; x = 400f; width = 400f; height = 800f }
            val a = entry(visit = 1L, nodeId = 10, order = 0, colX = 0f, colW = 400f, column = 0)
            val b = entry(visit = 2L, nodeId = 20, order = 0, colX = 400f, colW = 400f, column = 1)
            entries.add(a); entries.add(b); entryByNode[10] = a; entryByNode[20] = b
        }
        ctrl.onSceneUpdated(splitUncovered, hasOpenDialog = false, nowMs = 7000L)
        requireEquals(ExactPredictiveBack.Phase.SETTLING_COMMIT, ctrl.phase, "split modal enters commit exit")
        // Now pane 20 gets covered by a new push during the 120ms exit: node 20 must leave incomingNodeIds.
        splitUncovered.nodes[20]!!.flags = FLAG_COVERED
        ctrl.onSceneUpdated(splitUncovered, hasOpenDialog = false, nowMs = 7030L)
        requireEquals(true, ctrl.isIncomingNode(10), "uncovered pane 10 stays in exit")
        requireEquals(false, ctrl.isIncomingNode(20), "newly covered pane 20 dropped from incoming set")
        ctrl.resetImmediate()

        // Ancestor clip rect captures persistent chrome outlet offset (y = 56dp at density 2 -> top = 112px).
        val ancClip = FloatArray(4)
        requireEquals(true, ExactPredictiveBack.computeAncestorClipRect(scene, 4, density = 2f, outRect4 = ancClip), "ancestor clip computed")
        requireApprox(112f, ancClip[1], 1e-3f, "ancestor clip top preserves 56dp header chrome")

        // 9. Sheet closedby 0 -> 2 mid-swipe transition stays fenced until terminal callback.
        val sheet = SheetPredictiveBackState()
        requireEquals(false, sheet.onStarted(0, reducedMotion = false, dismissable = false), "closedby=none does not scrub")
        requireEquals(0L, sheet.onInvoked(), "releasing swipe started under closedby=none stays fenced even if closedby became 2")
        val sTok = sheet.onInvoked()
        requireTrue(sTok > 0L) { "subsequent direct Back on dismissable sheet succeeds" }
        requireEquals(false, sheet.onDismissRefused(sTok, 50L), "settle direct Back before next gesture")
        requireEquals(false, sheet.onStarted(0, reducedMotion = false, dismissable = false), "closedby=none 2")
        requireEquals(false, sheet.onCancelled(100L), "cancelling closedby=none swipe clears invalidation")
        requireTrue(sheet.onInvoked() > 0L) { "direct Back after cancelled closedby=none swipe succeeds" }

        // 10. computeLocalFieldClip intersects stationary split-column & outer clips in screen space
        //     (inverse-transformed through StackFrame so neither swipe edge leaks past stationary clips).
        val outerClipScene = buildPushedStackScene().apply {
            nodes[2]!!.apply {
                clipEnabled = true
                clipX = 0f; clipY = 0f; clipW = 200f; clipH = 800f
            }
            val splitOut = entry(visit = 20L, nodeId = 4, order = 1, colX = 0f, colW = 180f, column = 1, isBackTop = true)
            entryByNode[4] = splitOut
        }
        val outClip = IntArray(4)
        // Identity check: at density=2, split colW = 180dp = 360px. Field x=200px, w=300px -> right clips at 160px.
        val clipped = ExactPredictiveBack.computeLocalFieldClip(
            scene = outerClipScene,
            fieldNodeId = 5,
            outgoingRootId = 4,
            fieldLeftPx = 200,
            fieldTopPx = 200,
            fieldWidthPx = 300,
            fieldHeightPx = 80,
            density = 2f,
            outClip = outClip,
        )
        requireEquals(true, clipped, "field overflowing split column is clipped")
        requireEquals(160, outClip[2], "clip right matches split colW boundary at identity")

        // Non-identity left-edge AND right-edge swipes: transformed clip edges must stay <= stationary outerR (360px) and >= outerL (0px).
        for (edge in intArrayOf(ExactPredictiveBack.EDGE_LEFT, ExactPredictiveBack.EDGE_RIGHT)) {
            for (prog in floatArrayOf(0.5f, 1.0f)) {
                val frame = ExactPredictiveBack.computeStackFrame(
                    rawProgress = prog,
                    swipeEdge = edge,
                    touchYPx = 400f,
                    startTouchYPx = 400f,
                    containerWidthPx = 824f,
                    containerHeightPx = 1600f,
                    density = 2f,
                    backGuarded = false,
                )
                val edgeClip = IntArray(4)
                val isClipped = ExactPredictiveBack.computeLocalFieldClip(
                    scene = outerClipScene,
                    fieldNodeId = 5,
                    outgoingRootId = 4,
                    fieldLeftPx = 200,
                    fieldTopPx = 200,
                    fieldWidthPx = 300,
                    fieldHeightPx = 80,
                    density = 2f,
                    outClip = edgeClip,
                    frame = frame,
                    outgoingAbsXPx = 0f,
                    outgoingAbsYPx = 112f,
                )
                requireEquals(true, isClipped, "transformed field clipped against stationary colW (edge=$edge, prog=$prog)")
                val mappedRight = frame.pivotXPx + ((200f + edgeClip[2]) - frame.pivotXPx) * frame.outgoingScale + frame.outgoingTxPx
                val mappedLeft = frame.pivotXPx + ((200f + edgeClip[0]) - frame.pivotXPx) * frame.outgoingScale + frame.outgoingTxPx
                requireTrue(mappedRight <= 360.01f) {
                    "transformed right edge ($mappedRight) leaked past stationary colW=360 (edge=$edge, prog=$prog)"
                }
                requireTrue(mappedLeft >= -0.01f) {
                    "transformed left edge ($mappedLeft) leaked past stationary colL=0 (edge=$edge, prog=$prog)"
                }
            }
        }

        // 7. resetImmediate() during an active swipe (decode failure / pause) preserves swipe
        //    invalidation so a subsequent onInvoked() returns 0L instead of UNSET_VISIT (-1L).
        val pauseCtrl = PredictiveBackController()
        val pauseScene = buildPushedStackScene()
        requireEquals(true, pauseCtrl.onStarted(pauseScene, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "start swipe before resetImmediate")
        pauseCtrl.resetImmediate() // default clearGestureFence = false
        requireEquals(ExactPredictiveBack.Phase.IDLE, pauseCtrl.phase, "preview cleared on resetImmediate")
        requireEquals(0L, pauseCtrl.onInvoked(), "resetImmediate mid-swipe must fence release out instead of UNSET_VISIT")
        // After terminal release (or explicit detach clear), a fresh direct Back works again.
        pauseCtrl.resetImmediate(clearGestureFence = true)
        requireTrue(pauseCtrl.onInvoked() > 0L) { "fresh direct Back after clearGestureFence=true commits" }
        requireEquals(ExactPredictiveBack.UNSET_VISIT, pauseCtrl.lastInvokedExpectedVisit, "fresh direct Back uses UNSET_VISIT")

        // 8. Temporary geometry loss mid-scrub (height=0 while isBackTop visit unchanged) drops
        //    visual preview only and keeps swipe visit fencing intact.
        val geomCtrl = PredictiveBackController()
        val geomScene = buildPushedStackScene()
        requireEquals(true, geomCtrl.onStarted(geomScene, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "start scrub before geometry loss")
        geomScene.nodes[4]!!.height = 0f
        requireEquals(true, geomCtrl.onSceneUpdated(geomScene, hasOpenDialog = false, nowMs = 500L), "temporary zero height drops visual preview")
        requireEquals(ExactPredictiveBack.Phase.IDLE, geomCtrl.phase, "visual preview cleared on zero height")
        requireTrue(geomCtrl.onInvoked() > 0L) { "release while same visit stays top must still commit" }
        requireEquals(20L, geomCtrl.lastInvokedExpectedVisit, "visit fence preserved across temporary geometry loss")

        // 9. An unmounted preceding modal (nodeId == 0) between base and top modal must NOT be
        //    skipped to wrongly reveal the covered base route beneath it.
        val unmountedMidModal = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 412f; height = 800f; children = intArrayOf(10, 30) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 412f; height = 800f; flags = FLAG_COVERED }
            nodes[30] = SceneNode(30).apply { parentId = 1; width = 412f; height = 800f }
            val base = entry(visit = 1L, nodeId = 10, order = 0, modalGroup = 0)
            val midUnmounted = entry(visit = 2L, nodeId = 0, order = 0, modalGroup = 1)
            val topModal = entry(visit = 3L, nodeId = 30, order = 0, modalGroup = 2, isBackTop = true)
            entries.add(base); entries.add(midUnmounted); entries.add(topModal)
            entryByNode[10] = base; entryByNode[30] = topModal
        }
        val unmountedTarget = ExactPredictiveBack.resolveStackTarget(unmountedMidModal)!!
        requireEquals(0, unmountedTarget.incomingNodeIds.size, "unmounted preceding modal must block revealing covered base route")

        // 10. Reduced-motion / direct sheet Back enters COMMITTING (progress == 0f) so duplicate
        //     Back and backdrop taps are excluded until refusal or commit timeout settles.
        val rmSheet = SheetPredictiveBackState()
        requireEquals(false, rmSheet.onStarted(0, reducedMotion = true, dismissable = true), "reduced-motion sheet skips scrub")
        val rmToken = rmSheet.onInvoked()
        requireTrue(rmToken > 0L) { "reduced-motion sheet commit issues positive token" }
        requireEquals(SheetPredictiveBackState.Phase.COMMITTING, rmSheet.phase, "reduced-motion sheet enters COMMITTING")
        requireEquals(0f, rmSheet.progress, "reduced-motion sheet keeps zero progress")
        requireEquals(0L, rmSheet.onInvoked(), "duplicate Back refused while reduced-motion sheet is COMMITTING")
        requireEquals(false, rmSheet.onDismissRefused(rmToken, 1000L), "refusal at progress=0 settles immediately to IDLE")
        requireEquals(SheetPredictiveBackState.Phase.IDLE, rmSheet.phase, "sheet returns to IDLE after refusal")

        // 11. SceneState.predictiveBackEnabled aligns with ExactPredictiveBack.resolveBackTopVisit.
        val dupTop = SceneState().apply {
            entries.add(entry(visit = 1L, nodeId = 3, order = 0, isBackTop = true))
            entries.add(entry(visit = 2L, nodeId = 4, order = 1, isBackTop = true))
        }
        requireEquals(false, dupTop.predictiveBackEnabled(), "duplicate isBackTop disables predictive back")
        val dialogTop = SceneState().apply {
            nodes[10] = SceneNode(10).apply { flags = FLAG_DIALOG_ROOT }
            entries.add(entry(visit = 1L, nodeId = 10, order = 0, isBackTop = true))
        }
        requireEquals(false, dialogTop.predictiveBackEnabled(), "dialog-root isBackTop disables predictive back")

        // 12. Direct onInvoked() during COMMITTING (when !swipeActive) returns 0L without
        //     disturbing commitToken or dispatching an unqualified UNSET_VISIT.
        val dupCtrl = PredictiveBackController()
        val dupScene = buildPushedStackScene()
        requireEquals(true, dupCtrl.onStarted(dupScene, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "start swipe before direct Back")
        dupCtrl.onProgressed(0.7f, ExactPredictiveBack.EDGE_LEFT, 400f)
        val dupFirstTok = dupCtrl.onInvoked()
        requireTrue(dupFirstTok > 0L) { "first commit succeeds" }
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, dupCtrl.phase, "controller committing")
        requireEquals(0L, dupCtrl.onInvoked(), "direct Back during COMMITTING refused")
        requireEquals(dupFirstTok, dupCtrl.commitToken, "commitToken preserved after refused direct Back")
        requireEquals(ExactPredictiveBack.Phase.COMMITTING, dupCtrl.phase, "still COMMITTING")

        // 13. Incoming route hosting a native video skips 120ms SETTLING_COMMIT (and exits if video mounts).
        val vidScene = buildPushedStackScene()
        val vidCtrl = PredictiveBackController()
        requireEquals(true, vidCtrl.onStarted(vidScene, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "start swipe over video home")
        vidCtrl.onProgressed(0.8f, ExactPredictiveBack.EDGE_LEFT, 400f)
        requireTrue(vidCtrl.onInvoked() > 0L) { "commit over video home" }
        val poppedVid = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 412f; height = 800f; children = intArrayOf(3) }
            nodes[3] = SceneNode(3).apply { parentId = 1; width = 412f; height = 800f }
            val home = entry(visit = 10L, nodeId = 3, order = 0)
            entries.add(home); entryByNode[3] = home
        }
        requireEquals(true, vidCtrl.onSceneUpdated(poppedVid, hasOpenDialog = false, nowMs = 8000L, videoAncestorCheck = { it == 3 }), "pop over video clears preview")
        requireEquals(ExactPredictiveBack.Phase.IDLE, vidCtrl.phase, "incoming video skips SETTLING_COMMIT so TextureView is never concealed")

        // Incoming route whose root node itself is KIND_VIDEO also skips SETTLING_COMMIT.
        val rootVidCtrl = PredictiveBackController()
        requireEquals(true, rootVidCtrl.onStarted(vidScene, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "start swipe over KIND_VIDEO root")
        rootVidCtrl.onProgressed(0.8f, ExactPredictiveBack.EDGE_LEFT, 400f)
        requireTrue(rootVidCtrl.onInvoked() > 0L) { "commit over KIND_VIDEO root" }
        poppedVid.nodes[3]!!.kind = KIND_VIDEO
        requireEquals(true, rootVidCtrl.onSceneUpdated(poppedVid, hasOpenDialog = false, nowMs = 8050L, videoAncestorCheck = { false }), "pop over KIND_VIDEO root clears preview")
        requireEquals(ExactPredictiveBack.Phase.IDLE, rootVidCtrl.phase, "KIND_VIDEO incoming root skips SETTLING_COMMIT")

        // 14. A queued second swipe during SETTLING_COMMIT is invalidated if a dialog opens
        //     during the 120ms exit glide, so releasing after the dialog closes returns 0L.
        val q3 = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 412f; height = 800f; children = intArrayOf(3, 4, 5) }
            nodes[3] = SceneNode(3).apply { parentId = 1; width = 412f; height = 800f; flags = FLAG_COVERED }
            nodes[4] = SceneNode(4).apply { parentId = 1; width = 412f; height = 800f; flags = FLAG_COVERED }
            nodes[5] = SceneNode(5).apply { parentId = 1; width = 412f; height = 800f }
            val h = entry(visit = 10L, nodeId = 3, order = 0)
            val d = entry(visit = 20L, nodeId = 4, order = 1, isBackIncoming = true)
            val e = entry(visit = 30L, nodeId = 5, order = 2, isBackTop = true)
            entries.add(h); entries.add(d); entries.add(e)
            entryByNode[3] = h; entryByNode[4] = d; entryByNode[5] = e
        }
        val qCtrl = PredictiveBackController()
        requireEquals(true, qCtrl.onStarted(q3, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "start swipe 1 on Extra")
        qCtrl.onProgressed(0.75f, ExactPredictiveBack.EDGE_LEFT, 400f)
        requireTrue(qCtrl.onInvoked() > 0L) { "commit swipe 1 on Extra" }
        requireEquals(false, qCtrl.onStarted(q3, ExactPredictiveBack.EDGE_LEFT, 400f, reducedMotion = false, hasOpenDialog = false), "queue swipe 2 targeting Detail (20L)")
        val q2 = buildPushedStackScene() // Extra popped, Detail (20L) now top and uncovered
        requireEquals(true, qCtrl.onSceneUpdated(q2, hasOpenDialog = false, nowMs = 8100L), "enter 120ms SETTLING_COMMIT")
        requireEquals(ExactPredictiveBack.Phase.SETTLING_COMMIT, qCtrl.phase, "controller in SETTLING_COMMIT")
        requireEquals(true, qCtrl.onSceneUpdated(q2, hasOpenDialog = true, nowMs = 8120L), "dialog opening during SETTLING_COMMIT clears exit and invalidates swipe 2")
        requireEquals(0L, qCtrl.onInvoked(), "releasing swipe 2 after intervening dialog returns 0L")

        // 15. Non-topmost sheet onStarted invalidates the swipe so releasing after top closes returns 0L.
        val nonTopSheet = SheetPredictiveBackState()
        requireEquals(false, nonTopSheet.onStarted(0, reducedMotion = false, dismissable = false), "non-topmost sheet onStarted invalidates")
        requireEquals(0L, nonTopSheet.onInvoked(), "non-topmost swipe stays fenced on release")

        // 16. An unmounted intermediate non-modal visit (nodeId=0, outlet=0) emits no isBackIncoming
        //     from the engine, so C never reveals covered A or predicts A as singleIncomingVisit.
        val unmountedMidStack = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply { width = 412f; height = 800f; children = intArrayOf(10, 30) }
            nodes[10] = SceneNode(10).apply { parentId = 1; width = 412f; height = 800f; flags = FLAG_COVERED }
            nodes[30] = SceneNode(30).apply { parentId = 1; width = 412f; height = 800f }
            val a = entry(visit = 1L, nodeId = 10, order = 0, outlet = 1, column = 0)
            val bUnmounted = entry(visit = 2L, nodeId = 0, order = 1, outlet = 0, column = 0)
            val c = entry(visit = 3L, nodeId = 30, order = 2, outlet = 1, column = 0, isBackTop = true)
            entries.add(a); entries.add(bUnmounted); entries.add(c)
            entryByNode[10] = a; entryByNode[30] = c
        }
        val midStackTarget = ExactPredictiveBack.resolveStackTarget(unmountedMidStack)!!
        requireEquals(0, midStackTarget.incomingNodeIds.size, "unmounted intermediate non-modal blocks revealing A")
        requireEquals(ExactPredictiveBack.UNSET_VISIT, midStackTarget.singleIncomingVisit, "unmounted intermediate suppresses successor prediction")

        // 17. Inspector dismiss_group projection: engine marks base A (not dismissed M1) as isBackIncoming,
        //     so resolveStackTarget previews A and sets singleIncomingVisit = A.visit.
        val inspectorGroup = SceneState().apply {
            roots = intArrayOf(1)
            nodes[1] = SceneNode(1).apply {
                width = 412f
                height = 800f
                children = intArrayOf(10, 20, 30)
            }
            nodes[10] = SceneNode(10).apply {
                parentId = 1
                width = 412f
                height = 800f
                flags = FLAG_COVERED
            }
            nodes[20] = SceneNode(20).apply {
                parentId = 1
                width = 412f
                height = 800f
                flags = FLAG_COVERED
            }
            nodes[30] = SceneNode(30).apply {
                parentId = 1
                width = 412f
                height = 800f
            }
            val a = entry(visit = 1L, nodeId = 10, order = 0, modalGroup = 0, isBackIncoming = true)
            val m1 = entry(visit = 2L, nodeId = 20, order = 1, modalGroup = 5)
            val insp = entry(visit = 3L, nodeId = 30, order = 2, modalGroup = 5, isBackTop = true)
            entries.add(a)
            entries.add(m1)
            entries.add(insp)
            entryByNode[10] = a
            entryByNode[20] = m1
            entryByNode[30] = insp
        }
        val inspTarget = ExactPredictiveBack.resolveStackTarget(inspectorGroup)!!
        requireEquals(10, inspTarget.primaryIncomingNodeId, "inspector dismiss_group previews base A")
        requireEquals(1L, inspTarget.singleIncomingVisit, "inspector dismiss_group fences second swipe to base A")
    }

    private data class BackExpectation(
        val name: String,
        val expectedVisit: Long,
        val expectedOutNode: Int,
        val expectedGuarded: Boolean,
        val expectedIncoming: IntArray,
        val successor: Long,
    )

    private fun BackExpectation.check(scene: SceneState) {
        val target = ExactPredictiveBack.resolveStackTarget(scene)
        requireTrue(target != null) {
            val n = scene.nodes[expectedOutNode]
            "parity[$name]: resolveStackTarget returned null; enabled=${scene.predictiveBackEnabled()}, entries=${scene.entries}, outNode=(id=$expectedOutNode present=${n != null} covered=${n?.isCovered} w=${n?.width} h=${n?.height} dialog=${n?.isDialogRoot})"
        }
        requireEquals(expectedVisit, target!!.outgoingVisit, "parity[$name] outgoingVisit")
        requireEquals(expectedOutNode, target.outgoingNodeId, "parity[$name] outgoingNodeId")
        requireEquals(expectedGuarded, target.backGuarded, "parity[$name] backGuarded")
        val actualIncoming = target.incomingNodeIds.sortedArray()
        requireTrue(actualIncoming.contentEquals(expectedIncoming)) {
            "parity[$name] incomingNodeIds: expected ${expectedIncoming.contentToString()}, got ${actualIncoming.contentToString()}"
        }
        requireEquals(successor, target.singleIncomingVisit, "parity[$name] singleIncomingVisit")
    }

    private fun ByteBuffer.readCount(label: String, width: Int = 1): Int {
        val count = if (remaining() >= Int.SIZE_BYTES) int else -1
        requireTrue(count in 0..remaining() / width) { "invalid engine $label" }
        return count
    }

    private fun ByteBuffer.readBytes(label: String): ByteArray =
        ByteArray(readCount(label)).also { get(it) }

    private fun testRealEngineWireParity(fixtureFile: File) {
        val buf = ByteBuffer.wrap(fixtureFile.readBytes()).order(ByteOrder.LITTLE_ENDIAN)
        val caseCount = buf.int
        requireEquals(10, caseCount, "real-engine parity cases")
        val verified = mutableSetOf<String>()
        data class Page(val controls: Set<Pair<String, Boolean>>)
        data class BackFrame(val outgoing: Page, val incoming: Page?)
        val transitions = mutableSetOf<BackFrame>()
        var seededCaught = false
        repeat(caseCount) {
            val name = try {
                buf.readBytes("name length").decodeToString(throwOnInvalidSequence = true)
            } catch (e: CharacterCodingException) {
                throw AssertionError("invalid engine case name", e)
            }
            requireTrue(name.isNotBlank()) { "empty engine case name" }
            val scene = SceneState()
            repeat(buf.readCount("delta count", Int.SIZE_BYTES)) { index ->
                val delta = buf.readBytes("delta length")
                val generation = scene.generation
                val revision = scene.revision
                scene.applyDelta(delta)
                requireTrue(index == 0 || scene.generation == generation) {
                    "engine generation changed during $name"
                }
                requireTrue(index == 0 || scene.revision > revision) {
                    "engine revision did not advance during $name"
                }
            }
            requireTrue(scene.entries.map { it.visit }.toSet().size == scene.entries.size) {
                "duplicate engine visit during $name"
            }
            val expectedVisit = buf.long
            val expectedOutNode = buf.int
            val guard = buf.get().toInt()
            requireTrue(guard in 0..1) { "invalid engine guard byte for $name" }
            val expectedGuarded = guard == 1
            val incCount = buf.readCount("incoming count", Int.SIZE_BYTES + Long.SIZE_BYTES)
            val revealed = List(incCount) { buf.int to buf.long }
            val expectedIncoming = revealed.map { it.first }.toIntArray()
            val successor = revealed.singleOrNull()?.second ?: ExactPredictiveBack.UNSET_VISIT
            val expected = BackExpectation(name, expectedVisit, expectedOutNode, expectedGuarded, expectedIncoming, successor)
            expected.check(scene)
            // Each unguarded fixture reveals one page, including the wide split.
            requireEquals(if (expectedGuarded) 0 else 1, incCount, "parity[$name] revealed entries")
            val marked = scene.entries.filter { it.isBackIncoming }
            requireTrue(marked.all { it.selected }) { "unselected incoming entry during $name" }
            requireTrue(marked.map { it.nodeId to it.visit } == revealed) {
                "incorrect engine incoming markers during $name"
            }
            // These fixture pages put their test IDs on direct children. Node IDs can repeat
            // across sessions, and the same guard can be enabled or disabled.
            fun page(entry: SceneEntry): Page {
                val controls = mutableSetOf<Pair<String, Boolean>>()
                for (id in scene.nodes.getValue(entry.nodeId).children) {
                    val child = scene.nodes.getValue(id)
                    if (child.testId.isNotEmpty()) controls.add(child.testId to child.isDisabled)
                }
                requireTrue(controls.isNotEmpty()) { "unnamed engine page during $name" }
                return Page(controls)
            }
            val top = scene.entries.single { it.isBackTop }
            val frame = BackFrame(page(top), marked.singleOrNull()?.let(::page))
            requireTrue(transitions.add(frame)) { "repeated engine transition for $name" }

            if (!seededCaught && scene.entries.size >= 2 && !expectedGuarded && expectedIncoming.isNotEmpty()) {
                fun refuse(reason: String, check: () -> Unit) {
                    try {
                        check()
                    } catch (error: AssertionError) {
                        requireEquals("parity[$name] $reason", error.message, "parity refusal")
                        return
                    }
                    throw AssertionError("parity[$name] accepted $reason")
                }
                val visit = expectedVisit xor 1L
                refuse("outgoingVisit: expected <$visit>, got <$expectedVisit>") {
                    expected.copy(expectedVisit = visit).check(scene)
                }
                val node = expectedOutNode xor 1
                refuse("outgoingNodeId: expected <$node>, got <$expectedOutNode>") {
                    expected.copy(expectedOutNode = node).check(scene)
                }
                val incoming = expectedIncoming.copyOf().apply { this[0] = this[0] xor 1 }
                refuse("incomingNodeIds: expected ${incoming.contentToString()}, got ${expectedIncoming.contentToString()}") {
                    expected.copy(expectedIncoming = incoming).check(scene)
                }

                fun withEntries(change: (SceneEntry) -> SceneEntry) = SceneState().apply {
                    roots = scene.roots
                    nodes.putAll(scene.nodes)
                    for (entry in scene.entries) {
                        val changed = change(entry)
                        entries.add(changed)
                        if (changed.nodeId != 0) entryByNode[changed.nodeId] = changed
                    }
                }

                // Move only the marker. The original order still identifies the outgoing entry.
                val other = scene.entries.first { it.visit != expectedVisit && it.selected && !it.isPlaceholder }
                val moved = withEntries { it.copy(isBackTop = it.visit == other.visit) }
                requireEquals(null, ExactPredictiveBack.resolveStackTarget(moved), "covered isBackTop")
                val stripped = withEntries { it.copy(isBackTop = false) }
                requireEquals(null, ExactPredictiveBack.resolveStackTarget(stripped), "missing isBackTop")
                val hidden = withEntries { it.copy(isBackIncoming = false) }
                refuse("incomingNodeIds: expected ${expectedIncoming.contentToString()}, got []") {
                    expected.check(hidden)
                }
                seededCaught = true
            }
            verified += name
        }
        requireTrue(!buf.hasRemaining()) { "trailing bytes after the engine parity cases" }
        requireTrue(seededCaught) { "W1 seeded parity mutation must execute" }
        requireEquals(caseCount, verified.size, "distinct real-engine parity cases")
    }
}
