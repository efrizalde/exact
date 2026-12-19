package exact.android

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RenderNode
import exact.android.images.ImageStore
import android.os.Build
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeProvider
import android.widget.EdgeEffect
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * HWUI RenderNode-backed scene canvas with native OverScroller physics, API 35+ adaptive
 * refresh rate velocity hints, quiet-interval scroll filtering, hardware BitmapShader
 * rounded imagery, and native AccessibilityNodeProvider.
 */
class ExactCanvasView(
    context: Context,
    private val scene: SceneState,
    private val measurer: TextMeasurer,
    private val images: ImageStore,
    private val vectors: ExactVectorRenderer,
    private val themeState: ExactThemeState,
    private val onPress: (Long, Int, Int) -> Unit,
    private val onScrollReport: (Int, Float) -> Unit,
    private val onGestureCommit: (Long, Int, Int, Int, String) -> Unit,
    // A scroll the view applies itself, before the session hears of it: native fields move.
    private val onLocalScroll: () -> Unit,
) : View(context) {
    private val density = resources.displayMetrics.density
    private val symbols = ExactSymbolRenderer()
    internal fun heightSettlement(id: Int) = gestures.heightSettlement(id)
    internal fun gestureTransform(id: Int): GestureController.TransformState? = gestures.transformFor(id)
    internal fun hasActiveGestureTransforms(): Boolean = gestures.hasActiveTransforms()
    internal fun hiddenReorderRowId(): Int = gestures.hiddenReorderRowId
    private var nativeTransformListener: (() -> Unit)? = null
    private var videoTransformListener: (() -> Unit)? = null
    private fun refreshTransformListener() {
        val nv = nativeTransformListener
        val vid = videoTransformListener
        gestures.onTransformUpdated = if (nv == null && vid == null) {
            null
        } else {
            {
                nv?.invoke()
                vid?.invoke()
            }
        }
    }

    internal fun setNativeViewTransformListener(listener: (() -> Unit)?) {
        nativeTransformListener = listener
        refreshTransformListener()
    }

    internal fun setVideoTransformListener(listener: (() -> Unit)?) {
        videoTransformListener = listener
        refreshTransformListener()
    }
    private var hardwareLayerRefs: Int = 0
    internal fun acquireHardwareLayer() {
        if (hardwareLayerRefs++ == 0) setLayerType(LAYER_TYPE_HARDWARE, null)
    }
    internal fun releaseHardwareLayer() {
        if (hardwareLayerRefs > 0 && --hardwareLayerRefs == 0) setLayerType(LAYER_TYPE_NONE, null)
    }
    internal var videoVisibleCheck: ((Int) -> Boolean)? = null
    internal var videoLiveSpecCheck: ((Int) -> Boolean)? = null
    internal var videoSpecAncestorCheck: ((Int) -> Boolean)? = null
    internal var nativeViewAncestorCheck: ((Int) -> Boolean)? = null
    internal var nativeViewSpecAncestorCheck: ((Int) -> Boolean)? = null
    internal var nativeViewPreLayerPunch: NativeViewPreLayerPunch? = null
    internal var nativeViewPunchClipOut: ((Canvas, Int, Float, Float, Float) -> Int)? = null
    internal var hasVisibleNativeViewAt: ((Float, Float) -> Boolean)? = null
    private inline val nativeViewsEnabled: Boolean
        get() = EXACT_NATIVE_VIEWS_ENABLED && (nativeViewAncestorCheck != null || scene.trackNativeViews)
    private var handlingNativeHandoff: Boolean = false

    internal fun dispatchNativeViewHandoffTouch(event: MotionEvent): Boolean {
        val prev = handlingNativeHandoff
        handlingNativeHandoff = true
        return try {
            onTouchEvent(event)
        } finally {
            handlingNativeHandoff = prev
        }
    }
    internal val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val minFlingVel = ViewConfiguration.get(context).scaledMinimumFlingVelocity
    private val maxFlingVel = ViewConfiguration.get(context).scaledMaximumFlingVelocity
    private val gestures: GestureController = GestureController(
        this,
        scene,
        density,
        touchSlop / density,
        onCommit = { nodeId, wireKind, payload ->
            val node = scene.nodes[nodeId]
            if (node == null) {
                if (wireKind == 17) rejectReorderHold()
                return@GestureController
            }
            onGestureCommit(scene.revision, nodeId, node.generation, wireKind, payload)
        },
        onAutoScroll = { node, force ->
            scrolledLocally(node)
            if (!node.reportsScrollX) maybeReportScroll(node, force = force)
        },
        onTransformsChanged = { ax.onVisibilityGeometryChanged() },
    )
    private val ax: CanvasAccessibility = CanvasAccessibility(
        this,
        scene,
        gestures,
        onPress,
        onScrollAction = ::applyScrollStep,
    )

    private val primitives = CanvasPrimitives(density, measurer, vectors, themeState)

    private val scroller = OverScroller(context)
    private val topEdge = EdgeEffect(context)
    private val bottomEdge = EdgeEffect(context)
    private val leftEdge = EdgeEffect(context)
    private val rightEdge = EdgeEffect(context)
    private var velocityTracker: VelocityTracker? = null

    private var activeScrollId: Int = 0
    private var activeScrollAxis: Int = SCROLL_AXIS_NONE
    private var downHit: CanvasHitResult? = null
    private var downTargetId: Int = 0
    private var downTargetGen: Int = 0
    private var downTargetRev: Long = 0L
    private var downX: Float = 0f
    private var downY: Float = 0f
    private var lastX: Float = 0f
    private var lastY: Float = 0f
    private var dragging: Boolean = false
    private var flinging: Boolean = false
    private var flingGeneration = 0
    private var deferredScrollNodeId: Int = 0
    private var deferredGeneration = 0
    private var deferredAcross = false
    private var pendingScrolls = if (LIST_REVEALS) LinkedHashMap<Int, Pair<Int, Boolean>>() else null
    private var lastReportedScrollNodeId: Int = 0
    private var lastReportedOffset = -1f
    private var lastReportedGeneration = 0
    private var lastReportedAcross = false
    private var lastGesturesVersion: Int = -1
    private var scrollReportInFlight: Boolean = false

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
    }

    internal fun exposedAccessibilityIds(): Set<Int> = ax.exposedVirtualIds()

    internal fun layoutFrame() {
        if (nativeViewsEnabled) scene.nativeViewLayoutSeq++
        gestures.onTransformUpdated?.invoke()
        invalidate()
        ax.onVisibilityGeometryChanged()
    }

    internal fun syncGesturesFromScene() {
        if (lastGesturesVersion != scene.gesturesVersion) {
            lastGesturesVersion = scene.gesturesVersion
            gestures.syncFromScene()
        }
    }

    fun onSceneUpdated() {
        syncGesturesFromScene()
        // A replaced owner or a removed destination row ends the motion. App writes stop it in applyAuthoredScroll.
        if (flinging && (scene.nodes[activeScrollId]?.generation != flingGeneration ||
                LIST_REVEALS && downHit?.landing?.let { it() == null } == true)
        ) stopFling()
        if (activeScrollId != 0 && downHit?.live(scene, activeScrollId) == false) {
            activeScrollId = 0
            activeScrollAxis = SCROLL_AXIS_NONE
        }
        if (rippleNodeId != 0 && !isRippleTargetLive(scene, rippleNodeId, rippleNodeGen, renderRootOverride)) {
            clearPressRipple()
        }
        invalidate()
        ax.onSceneUpdated()
        sendPendingScroll()
    }

    internal fun scrolledLocally(node: SceneNode, syncOverlays: Boolean = true) {
        if (nativeViewsEnabled) scene.nativeViewLayoutSeq++
        if (rippleNodeId != 0) clearPressRipple()
        if (syncOverlays) onLocalScroll()
        ax.scrolled(node)
    }

    private fun clearPressRipple() {
        ripple.cancel()
        rippleNodeId = 0
        rippleNodeGen = 0
    }

    private fun cancelActivePress() {
        downTargetId = 0
        downTargetGen = 0
        if (rippleNodeId != 0) clearPressRipple()
    }

    internal fun cancelActiveInteractionForPredictiveBack() {
        cancelActivePress()
        releaseVelocityTracker()
        stopScroll()
        dragging = false
        activeScrollAxis = SCROLL_AXIS_NONE
        downHit = null
        releaseEdges()
    }

    private fun releaseEdges() {
        topEdge.onRelease()
        bottomEdge.onRelease()
        leftEdge.onRelease()
        rightEdge.onRelease()
    }

    private fun ensurePredictiveBack(): PredictiveBackController =
        predictiveBack ?: PredictiveBackController().also { predictiveBack = it }

    private fun ensurePbRender(): ExactPredictiveBackRenderer =
        pbRender ?: ExactPredictiveBackRenderer(density) {
            val pb = predictiveBack
            if (!isAttachedToWindow || pb == null) {
                cancelPredictiveBackImmediate(clearGestureFence = true)
                return@ExactPredictiveBackRenderer
            }
            val more = pb.stepAnimation(SystemClock.uptimeMillis())
            if (!more) pbRender?.discardExitSnapshot()
            notifyPredictiveBackTransform()
            invalidate()
            if (more) pbRender?.stepRunnable?.let { postOnAnimation(it) }
        }.also { pbRender = it }

    private fun currentPredictiveBackFrame(): ExactPredictiveBack.StackFrame? {
        if (!ExactPredictiveBack.ENABLED) return null
        val pb = predictiveBack ?: return null
        if (!pb.isActive) return null
        val outNode = if (pb.outgoingNodeId != 0) scene.nodes[pb.outgoingNodeId] else null
        val wPx = if (outNode != null && outNode.width > 0f) outNode.width * density else width.toFloat()
        val hPx = if (outNode != null && outNode.height > 0f) outNode.height * density else height.toFloat()
        return pb.currentFrame(wPx, hPx, density)
    }

    private fun notifyPredictiveBackTransform() {
        if (!ExactPredictiveBack.ENABLED) return
        val listener = onPredictiveBackTransformChanged ?: return
        val pb = predictiveBack
        val outId = if (renderRootOverride == 0 && pb != null && pb.isActive) pb.outgoingNodeId else 0
        val frame = if (outId != 0) currentPredictiveBackFrame() else null
        if (frame != null) {
            val origin = ExactPredictiveBack.absOriginPx(scene, outId, density)
            listener(frame, outId, ExactPredictiveBack.unpackOriginX(origin), ExactPredictiveBack.unpackOriginY(origin))
        } else {
            listener(null, 0, 0f, 0f)
        }
    }

    private fun nodeHasRenderOverlay(id: Int): Boolean {
        val k = scene.nodes[id]?.kind
        val vidCheck = if (EXACT_NATIVE_VIEWS_ENABLED) (videoSpecAncestorCheck ?: videoAncestorCheck) else videoAncestorCheck
        return k == KIND_VIDEO ||
            (nativeViewsEnabled && k == KIND_NATIVE_VIEW) ||
            vidCheck?.invoke(id) == true ||
            (nativeViewsEnabled && (nativeViewSpecAncestorCheck ?: nativeViewAncestorCheck)?.invoke(id) == true)
    }

    private fun outgoingHasRenderConflict(pb: PredictiveBackController): Boolean {
        val outId = pb.outgoingNodeId
        if (outId == 0 || scene.nodes[outId] == null) return false
        if (nodeHasRenderOverlay(outId) || (EXACT_NATIVE_VIEWS_ENABLED && pb.anyIncomingMatches(::nodeHasRenderOverlay))) {
            return true
        }
        val gt = gestures.transformFor(outId)
        return gt != null && (gt.hasNonIdentity() || !gt.heightOverride.isNaN())
    }

    private var commitSafetyRunnable: Runnable? = null
    private var commitSafetyToken: Long = 0L

    private fun clearCommitSafetyTimer() {
        commitSafetyRunnable?.let { removeCallbacks(it) }
        commitSafetyToken = 0L
    }

    private fun scheduleCommitSafetyTimer(token: Long) {
        commitSafetyRunnable?.let { removeCallbacks(it) }
        commitSafetyToken = token
        val r = commitSafetyRunnable ?: Runnable {
            val pb = predictiveBack
            if (pb != null && pb.onCommitTimeout(commitSafetyToken)) {
                commitSafetyToken = 0L
                pbRender?.discardExitSnapshot()
                swallowingTouchForPredictiveBack = false
                notifyPredictiveBackTransform()
                invalidate()
            }
        }.also { commitSafetyRunnable = it }
        postDelayed(r, ExactPredictiveBack.COMMIT_SAFETY_TIMEOUT_MS)
    }

    fun onPredictiveBackStarted(swipeEdge: Int, touchYPx: Float, hasOpenDialog: Boolean) {
        if (!ExactPredictiveBack.ENABLED) return
        val pb = ensurePredictiveBack()
        val wasActive = pb.isActive
        pbRender?.stepRunnable?.let { removeCallbacks(it) }
        if (pb.phase != ExactPredictiveBack.Phase.COMMITTING) {
            pbRender?.discardExitSnapshot()
        }
        val started = pb.onStarted(scene, swipeEdge, touchYPx, ExactPredictiveBack.isReducedMotion(), hasOpenDialog)
        if (started) {
            if (outgoingHasRenderConflict(pb)) {
                pb.suppressVisualPreviewKeepSwipe()
            } else {
                ensurePbRender()
                cancelActiveInteractionForPredictiveBack()
            }
        }
        if (wasActive || pb.isActive) {
            notifyPredictiveBackTransform()
            invalidate()
        }
    }

    fun onPredictiveBackProgressed(progress: Float, swipeEdge: Int, touchYPx: Float) {
        if (!ExactPredictiveBack.ENABLED) return
        val pb = predictiveBack ?: return
        if (pb.onProgressed(progress, swipeEdge, touchYPx)) {
            if (outgoingHasRenderConflict(pb)) {
                pb.suppressVisualPreviewKeepSwipe()
                pbRender?.discardExitSnapshot()
            }
            notifyPredictiveBackTransform()
            invalidate()
        }
    }

    fun onPredictiveBackCancelled() {
        if (!ExactPredictiveBack.ENABLED) return
        val pb = predictiveBack ?: return
        val wasActive = pb.isActive
        pbRender?.stepRunnable?.let { removeCallbacks(it) }
        if (pb.onCancelled(SystemClock.uptimeMillis())) {
            postOnAnimation(ensurePbRender().stepRunnable)
        } else if (pb.phase != ExactPredictiveBack.Phase.COMMITTING) {
            pbRender?.discardExitSnapshot()
        }
        if (wasActive || pb.isActive) {
            notifyPredictiveBackTransform()
            invalidate()
        }
    }

    fun onPredictiveBackInvoked(): Long {
        if (!ExactPredictiveBack.ENABLED) return -1L
        pbRender?.stepRunnable?.let { removeCallbacks(it) }
        val pb = ensurePredictiveBack()
        val token = pb.onInvoked()
        if (pb.phase == ExactPredictiveBack.Phase.COMMITTING) {
            if (token > 0L) scheduleCommitSafetyTimer(token)
            if (!pb.isActive) pbRender?.discardExitSnapshot()
        } else if (!pb.isActive) {
            clearCommitSafetyTimer()
            pbRender?.discardExitSnapshot()
        }
        notifyPredictiveBackTransform()
        invalidate()
        return token
    }

    fun lastPredictiveBackExpectedVisit(): Long =
        if (ExactPredictiveBack.ENABLED) {
            predictiveBack?.lastInvokedExpectedVisit ?: ExactPredictiveBack.UNSET_VISIT
        } else {
            ExactPredictiveBack.UNSET_VISIT
        }

    private fun previewConflictCheck(): ((Int) -> Boolean)? {
        val vidCheck = if (EXACT_NATIVE_VIEWS_ENABLED) (videoSpecAncestorCheck ?: videoAncestorCheck) else videoAncestorCheck
        if (!EXACT_NATIVE_VIEWS_ENABLED || (nativeViewSpecAncestorCheck == null && nativeViewAncestorCheck == null)) {
            return vidCheck
        }
        val nvCheck = nativeViewSpecAncestorCheck ?: nativeViewAncestorCheck
        return { id ->
            vidCheck?.invoke(id) == true || nvCheck?.invoke(id) == true
        }
    }
    fun onPredictiveBackSceneUpdated(hasOpenDialog: Boolean) {
        if (!ExactPredictiveBack.ENABLED) return
        val pb = predictiveBack ?: return
        val transitioned = pb.onSceneUpdated(scene, hasOpenDialog, SystemClock.uptimeMillis(), previewConflictCheck())
        if (pb.phase != ExactPredictiveBack.Phase.COMMITTING) {
            clearCommitSafetyTimer()
        }
        if (pb.phase == ExactPredictiveBack.Phase.SETTLING_COMMIT) {
            val r = ensurePbRender().stepRunnable
            removeCallbacks(r)
            postOnAnimation(r)
        } else if (transitioned) {
            pbRender?.stepRunnable?.let { removeCallbacks(it) }
            pbRender?.discardExitSnapshot()
        } else if (pb.isActive && outgoingHasRenderConflict(pb)) {
            pbRender?.stepRunnable?.let { removeCallbacks(it) }
            pbRender?.discardExitSnapshot()
            pb.suppressVisualPreviewKeepSwipe()
        }
        notifyPredictiveBackTransform()
    }

    fun onPredictiveBackCommitSettled(token: Long, hasOpenDialog: Boolean) {
        if (!ExactPredictiveBack.ENABLED) return
        val pb = predictiveBack ?: return
        val needsAnim = pb.onCommitSettled(token, scene, hasOpenDialog, SystemClock.uptimeMillis(), previewConflictCheck())
        if (pb.phase != ExactPredictiveBack.Phase.COMMITTING) {
            clearCommitSafetyTimer()
        }
        if (needsAnim) {
            val r = ensurePbRender().stepRunnable
            removeCallbacks(r)
            postOnAnimation(r)
        } else if (!pb.isActive) {
            pbRender?.discardExitSnapshot()
        }
        notifyPredictiveBackTransform()
        invalidate()
    }

    fun onPredictiveBackCallbackUnregistered() {
        if (!ExactPredictiveBack.ENABLED) return
        val pb = predictiveBack ?: return
        val wasActive = pb.isActive
        pb.onCallbackUnregistered()
        if (!pb.isActive) {
            clearCommitSafetyTimer()
            pbRender?.stepRunnable?.let { removeCallbacks(it) }
            pbRender?.discardExitSnapshot()
            swallowingTouchForPredictiveBack = false
            if (wasActive) {
                notifyPredictiveBackTransform()
                invalidate()
            }
        }
    }

    fun cancelPredictiveBackImmediate(clearGestureFence: Boolean = false) {
        if (!ExactPredictiveBack.ENABLED) return
        clearCommitSafetyTimer()
        pbRender?.stepRunnable?.let { removeCallbacks(it) }
        pbRender?.discardExitSnapshot()
        swallowingTouchForPredictiveBack = false
        val pb = predictiveBack ?: return
        val wasActive = pb.isActive
        pb.resetImmediate(clearGestureFence)
        if (wasActive) {
            notifyPredictiveBackTransform()
            invalidate()
        }
    }

    private fun stopScroll() {
        if (flinging) stopFling()
        else if (LIST_PLACEMENT) scene.placements.rest(scene, activeScrollId, downHit)
    }

    private fun stopFling(report: Boolean = true) {
        if (!flinging) return
        flinging = false
        if (LIST_REVEALS && downHit?.landing != null) {
            val owner = scene.glideOwner(downHit, activeScrollId, renderRootOverride)
            if (report && owner != null) maybeReportScroll(owner, true)
            else if (activeScrollId == deferredScrollNodeId) deferredScrollNodeId = 0
            downHit = null
        }
        scroller.abortAnimation()
        removeCallbacks(flingRunnable)
        reportVelocity(0f)
        if (LIST_PLACEMENT) scene.placements.rest(scene, activeScrollId, downHit)
        flushDeferredScroll()
    }

    // An app-written axis supersedes feedback and motion that came before it.
    internal fun applyAuthoredScroll() {
        if (scene.replaceDeferredScroll(deferredScrollNodeId, deferredGeneration, deferredAcross)) deferredScrollNodeId = 0
        if (scene.wroteScroll(lastReportedScrollNodeId, lastReportedAcross)) lastReportedScrollNodeId = 0
        if (flinging) scene.interruptScroll(
            activeScrollId, activeScrollAxis == SCROLL_AXIS_X, LIST_REVEALS && downHit?.landing != null, ::stopFling,
        )
        pendingScrolls = scene.queueScrollWrites(pendingScrolls, renderRootOverride)
    }

    internal fun revealRows(buf: java.nio.ByteBuffer, finalBatch: Boolean) {
        if (LIST_REVEALS) {
            val busy = dragging || gestures.isReorderAutoScrolling()
            val drag = if (busy) activeScrollId else 0
            val glide = if (flinging) activeScrollId else 0
            scene.revealRows(
                buf, velocityTracker != null || busy, drag, { maybeReportScroll(it, true) }, glide, { stopFling() }, renderRootOverride,
            ) { node, x, y, landing ->
                // Stopping a swipe flushes its last offset. A reveal has already replaced it.
                if (node.id == deferredScrollNodeId) deferredScrollNodeId = 0
                stopFling(activeScrollId != node.id)
                if (landing == null || !finalBatch || !android.animation.ValueAnimator.areAnimatorsEnabled()) {
                    applyScrollStep(node, ScrollStepResult(x, y))
                } else {
                    pendingScrolls!!.remove(node.id)
                    activeScrollId = node.id
                    downHit = CanvasHitResult().apply { trackScroll(node, landing) }
                    startListScroll(scroller, node, x, y, density)
                    flinging = true
                    flingGeneration = node.generation
                    scrolledLocally(node)
                    postOnAnimation(flingRunnable)
                }
            }
        }
    }

    internal fun revealField(focus: FieldFocus): Boolean {
        val moved = focus.reveal(scene, renderRootOverride) { node, y ->
            applyScrollStep(node, ScrollStepResult(node.scrollX, y), syncOverlays = false)
        }
        // An outer scroller can still clip the field until every offset has been applied.
        if (moved) onLocalScroll()
        return moved
    }

    private fun applyScrollStep(node: SceneNode, step: ScrollStepResult, syncOverlays: Boolean = true) {
        if (!LIST_PLACEMENT || node.id == activeScrollId) stopFling()
        val report = node.moveScroll(step.nextX, step.nextY)
        scrolledLocally(node, syncOverlays)
        if (report) maybeReportScroll(node, force = true)
        invalidate()
    }

    fun destroyGestures() = gestures.destroy()

    fun rejectReorderHold() = gestures.rejectReorderHold()

    private fun sendPendingScroll() {
        val pending = pendingScrolls ?: return
        if (!scrollReportInFlight) scene.takePendingScroll(pending, renderRootOverride)?.let(::sendScrollReport)
    }

    fun onScrollReportComplete(nodeId: Int, hasDelta: Boolean, quietLo: Float, quietHi: Float) {
        scrollReportInFlight = false
        if (!hasDelta) {
            val node = scene.nodes[nodeId]
            if (node != null && node.generation == lastReportedGeneration &&
                node.reportsScrollX == lastReportedAcross && quietLo <= quietHi
            ) {
                node.quietLo = quietLo
                node.quietHi = quietHi
            }
        }
        sendPendingScroll()
        flushDeferredScroll(settled = !dragging && !flinging && !gestures.isReorderAutoScrolling())
    }

    private fun reportVelocity(pxPerSec: Float) {
        if (Build.VERSION.SDK_INT >= 35) {
            try {
                frameContentVelocity = abs(pxPerSec)
            } catch (_: Throwable) {
            }
        }
    }

    private fun maybeReportScroll(node: SceneNode, force: Boolean) {
        if (LIST_PLACEMENT && !node.reportsScrollX && scene.placements.move(scene, node, force)) return
        val offset = node.reportOffset
        if (isUnboundedQuiet(node.quietLo, node.quietHi)) {
            if (deferredScrollNodeId == node.id) deferredScrollNodeId = 0
            return
        }
        val defer = scrollReportInFlight || !shouldWakeForScroll(offset, node.quietLo, node.quietHi, force)
        val pending = pendingScrolls
        if (pending != null) {
            deferredScrollNodeId = pending.nextDeferred(
                deferredScrollNodeId, deferredGeneration, deferredAcross, node.id, defer,
            )
        } else if (defer || deferredScrollNodeId == node.id) {
            deferredScrollNodeId = if (defer) node.id else 0
        }
        if (defer) {
            deferredGeneration = node.generation
            deferredAcross = node.reportsScrollX
            return
        }
        if (!force && lastReportedScrollNodeId == node.id && lastReportedGeneration == node.generation &&
            lastReportedAcross == node.reportsScrollX && offset == lastReportedOffset
        ) return
        sendScrollReport(node)
    }

    private fun sendScrollReport(node: SceneNode) {
        lastReportedScrollNodeId = node.id
        lastReportedGeneration = node.generation
        lastReportedAcross = node.reportsScrollX
        lastReportedOffset = node.reportOffset
        scrollReportInFlight = true
        onScrollReport(node.id, lastReportedOffset)
    }

    private fun flushDeferredScroll(settled: Boolean = true) {
        if (deferredScrollNodeId == 0 || scrollReportInFlight) return
        val node = scene.nodes[deferredScrollNodeId]
        deferredScrollNodeId = 0
        if (node == null || node.generation != deferredGeneration || node.reportsScrollX != deferredAcross) return
        if (pendingScrolls != null && !scene.canReplayScroll(node, renderRootOverride)) return
        maybeReportScroll(node, force = settled)
    }

    private val flingRunnable: Runnable = object : Runnable {
        override fun run() {
            if (!flinging) return
            val node = scene.nodes[activeScrollId]
            if (node == null || !scroller.computeScrollOffset()) {
                stopFling()
                invalidate()
                return
            }
            val landing = if (LIST_REVEALS) downHit?.landing else null
            val end = if (landing != null && scroller.isFinished) landing() ?: return stopFling() else null
            val across = activeScrollAxis == SCROLL_AXIS_X
            val newX = end?.first ?: if (across || landing != null) (scroller.currX / density).coerceIn(0f, node.maxScrollX) else node.scrollX
            val newY = end?.second ?: if (!across || landing != null) (scroller.currY / density).coerceIn(0f, node.maxScrollY) else node.scrollY
            val moved = newX != node.scrollX || newY != node.scrollY
            if (moved) {
                val report = node.moveScroll(newX, newY)
                scrolledLocally(node)
                reportVelocity(scroller.currVelocity)
                if (report && landing == null) maybeReportScroll(node, force = false)
            }
            if (scroller.isFinished) stopFling() else postOnAnimation(this)
            if (moved || !topEdge.isFinished || !bottomEdge.isFinished || !leftEdge.isFinished || !rightEdge.isFinished) {
                invalidate()
            }
        }
    }

    private val ripple = PressRipple(this, density)
    private val rippleCorners = FloatArray(4)
    private var rippleNodeId = 0
    private var rippleNodeGen = 0

    private var predictiveBack: PredictiveBackController? = null
    private var pbRender: ExactPredictiveBackRenderer? = null
    internal var onPredictiveBackTransformChanged: ((ExactPredictiveBack.StackFrame?, Int, Float, Float) -> Unit)? = null
    private var drawPbFrame: ExactPredictiveBack.StackFrame? = null
    private var swallowingTouchForPredictiveBack: Boolean = false

    var isDarkMode: Boolean = false
    var passThroughUnclaimedTouches: Boolean = false
    var renderRootOverride: Int = 0
    var isAnnouncementSurfaceActive: () -> Boolean = { true }
    var videoAncestorCheck: ((Int) -> Boolean)? = null
    var videoPreLayerPunch: ((Canvas, SceneNode, Float, Float, Float, Float, Int, (Int) -> GestureController.TransformState?, (Canvas, SceneNode, Float, Float) -> Unit) -> Unit)? = null
    private var clearVideoPaint: Paint? = null
    private fun videoClearPaint(): Paint = clearVideoPaint ?: Paint(Paint.ANTI_ALIAS_FLAG).apply {
        xfermode = android.graphics.PorterDuffXfermode(android.graphics.PorterDuff.Mode.CLEAR)
    }.also { clearVideoPaint = it }

    override fun onDraw(canvas: Canvas) {
        if (gestures.isAnimating()) ax.markGeometryStale()
        val onlyRoot = renderRootOverride
        drawPbFrame = if (ExactPredictiveBack.ENABLED && onlyRoot == 0) {
            val pb = predictiveBack
            if (pb != null && pb.isActive) {
                if (pb.outgoingNodeId != 0 && outgoingHasRenderConflict(pb)) {
                    pb.suppressVisualPreviewKeepSwipe()
                    pbRender?.discardExitSnapshot()
                    post { notifyPredictiveBackTransform() }
                    null
                } else {
                    currentPredictiveBackFrame()
                }
            } else {
                null
            }
        } else {
            null
        }
        try {
            if (onlyRoot != 0) {
                val root = scene.nodes[onlyRoot]
                if (root != null) {
                    val save = canvas.save()
                    val colX = scene.columnOf(onlyRoot)?.colX ?: 0f
                    canvas.translate(-(root.shownX + colX + scene.transforms.dx(root)) * density, -(root.shownY + scene.transforms.dy(root)) * density)
                    drawNode(canvas, root, canCache = false, cacheDepth = 0, allowDialogRoot = true)
                    canvas.restoreToCount(save)
                }
            } else {
                for (rootId in scene.roots) {
                    val root = scene.nodes[rootId] ?: continue
                    drawNode(canvas, root, canCache = true, cacheDepth = 0)
                }
                if (ExactPredictiveBack.ENABLED) {
                    val pb = predictiveBack
                    if (pb != null && pb.phase == ExactPredictiveBack.Phase.SETTLING_COMMIT) {
                        pbRender?.drawCommitExitOverlay(canvas, density, pb)
                    }
                }
            }
            gestures.drawReorderOverlay(canvas) { rec, row ->
                drawNodeBody(
                    rec,
                    row,
                    row.width * density,
                    row.height * density,
                    childrenCanCache = false,
                    childCacheDepth = 1,
                )
            }
            drawPressRipple(canvas)
        } finally {
            drawPbFrame = null
        }
    }

    private fun drawPressRipple(canvas: Canvas) {
        if (rippleNodeId == 0) return
        if (!isRippleTargetLive(scene, rippleNodeId, rippleNodeGen, renderRootOverride)) {
            clearPressRipple()
            return
        }
        if (!ripple.draw(canvas)) {
            rippleNodeId = 0
            rippleNodeGen = 0
        }
    }

    /** The scheme's colour for text that names none. */
    private fun ink(dark: Boolean = isDarkMode): Int = themeState.onSurfaceArgb(dark)

    private fun isOccludedByOpaqueChild(node: SceneNode, parentHasRadius: Boolean): Boolean {
        val pbOutId = if (ExactPredictiveBack.ENABLED && drawPbFrame != null) predictiveBack?.outgoingNodeId ?: 0 else 0
        return isNodeOccludedByOpaqueChild(
            scene, node, parentHasRadius, pbOutId, nativeViewsEnabled,
        ) { id -> gestures.transformFor(id) }
    }

    private fun isRotatedOverlayChild(child: SceneNode, cgt: GestureController.TransformState?): Boolean =
        EXACT_NATIVE_VIEWS_ENABLED &&
            cgt != null &&
            (cgt.rotateDeg != 0f || cgt.scale != 1f) &&
            (child.kind == KIND_VIDEO ||
                videoAncestorCheck?.invoke(child.id) == true ||
                (nativeViewsEnabled && child.kind == KIND_NATIVE_VIEW))

    private fun drawNode(
        canvas: Canvas,
        node: SceneNode,
        canCache: Boolean,
        cacheDepth: Int = 0,
        clipLeftDp: Float = Float.NEGATIVE_INFINITY,
        clipRightDp: Float = Float.POSITIVE_INFINITY,
        clipTopDp: Float = Float.NEGATIVE_INFINITY,
        clipBottomDp: Float = Float.POSITIVE_INFINITY,
        allowDialogRoot: Boolean = false,
        suppressVideoPunch: Boolean = false,
    ) {
        val pbFrame = if (ExactPredictiveBack.ENABLED) drawPbFrame else null
        val pb = if (ExactPredictiveBack.ENABLED && pbFrame != null) predictiveBack else null
        val isIncomingPreview = ExactPredictiveBack.ENABLED && pb != null && pb.isIncomingNode(node.id)
        val allowCovered = ExactPredictiveBack.ENABLED && isIncomingPreview && pb.phase != ExactPredictiveBack.Phase.SETTLING_COMMIT
        val isOutgoingPreview = ExactPredictiveBack.ENABLED && pb != null && node.id == pb.outgoingNodeId
        if (!allowCovered) {
            if (node.isCovered || (node.isDialogRoot && !allowDialogRoot) || node.opacity <= 0f || node.id == gestures.hiddenReorderRowId || primitives.isInvisibleLeaf(node, scene)) return
        } else if ((node.isDialogRoot && !allowDialogRoot) || node.opacity <= 0f || node.id == gestures.hiddenReorderRowId || primitives.isInvisibleLeaf(node, scene)) {
            return
        }
        val gt = gestures.transformFor(node.id)
        val colEntry = scene.columnOf(node.id)
        val colOffsetXPx = (colEntry?.colX ?: 0f) * density
        val xPx = (node.shownX + scene.transforms.dx(node)) * density + colOffsetXPx
        val yPx = (node.shownY + scene.transforms.dy(node)) * density
        val wPx = node.shownWidth * density
        val effHeightDp = gt.heightOr(node.shownHeight)
        val hPx = effHeightDp * density
        if (wPx <= 0f && hPx <= 0f && node.children.isEmpty()) return
        val colClipWPx = if (colEntry != null) colEntry.colW * density else 0f
        val hasVideoDescendant = videoAncestorCheck?.invoke(node.id) == true
        val hasNativeViewDescendant = nativeViewsEnabled && nativeViewAncestorCheck?.invoke(node.id) == true
        val hasOverlayDescendant = hasVideoDescendant || hasNativeViewDescendant
        val isOverlayLeaf = node.kind == KIND_VIDEO || (nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW)
        if (nativeViewsEnabled && gt != null && (gt.opacity <= 0f || gt.scale <= 0f) && (isOverlayLeaf || hasNativeViewDescendant)) return

        val shouldCache = canCache &&
            canvas.isHardwareAccelerated &&
            !node.isScrollable &&
            !scene.scrollAncestors.contains(node.id) &&
            !scene.gestureAncestors.contains(node.id) &&
            !scene.isOverflowAncestor(node.id) &&
            (pb == null || !pb.isBypassCacheNode(node.id)) &&
            !isOverlayLeaf &&
            node.kind != KIND_SVG &&
            !hasOverlayDescendant &&
            node.children.isNotEmpty() &&
            wPx >= 1f &&
            hPx >= 1f &&
            wPx <= MAX_RENDER_NODE_PX &&
            hPx <= MAX_RENDER_NODE_PX

        if (shouldCache) {
            val rw = ceil(wPx).toInt().coerceAtLeast(1)
            val rh = ceil(hPx).toInt().coerceAtLeast(1)
            val rn = node.renderNode ?: RenderNode("node-${node.id}").also { node.renderNode = it }
            if (node.renderDirty || rn.width != rw || rn.height != rh || !rn.hasDisplayList()) {
                rn.setPosition(0, 0, rw, rh)
                val rec = rn.beginRecording(rw, rh)
                // Allow one nested RenderNode tier inside tall multi-child containers (e.g. stress branches)
                // so a single leaf mutation re-records only its enclosing group instead of all 64+ leaves.
                val nestChildren = cacheDepth == 0 && node.children.size >= 4 && hPx >= 180f * density
                drawNodeBody(
                    rec,
                    node,
                    wPx,
                    hPx,
                    childrenCanCache = nestChildren,
                    childCacheDepth = cacheDepth + 1,
                )
                rn.endRecording()
                node.renderDirty = false
            }
            val save = canvas.save()
            if (gt != null && gt.hasNonIdentity()) {
                canvas.translate(xPx + gt.tx * density, yPx + gt.ty * density)
                if (gt.rotateDeg != 0f) canvas.rotate(gt.rotateDeg, wPx * 0.5f, hPx * 0.5f)
                if (gt.scale != 1f) canvas.scale(gt.scale, gt.scale, wPx * 0.5f, hPx * 0.5f)
                if (gt.opacity < 0.999f) {
                    canvas.saveLayerAlpha(0f, 0f, wPx, hPx, (gt.opacity * 255f).roundToInt().coerceIn(0, 255))
                }
            } else {
                canvas.translate(xPx.roundToInt().toFloat(), yPx.roundToInt().toFloat())
            }
            if (colClipWPx > 0f) {
                canvas.clipRect(0f, 0f, colClipWPx, hPx.coerceAtLeast(height.toFloat()))
            }
            canvas.drawRenderNode(rn)
            canvas.restoreToCount(save)
            return
        }

        if (ExactPredictiveBack.ENABLED && isIncomingPreview && pbFrame != null) {
            ensurePbRender().drawIncomingPreview(
                canvas, scene, node, isDarkMode, xPx, yPx, wPx, hPx,
                colClipWPx, height.toFloat(), density, gt, pbFrame,
            ) { targetCanvas ->
                drawNodeBody(
                    targetCanvas, node, wPx, hPx,
                    childrenCanCache = canCache, childCacheDepth = cacheDepth,
                    clipLeftDp = clipLeftDp, clipRightDp = clipRightDp,
                    clipTopDp = clipTopDp, clipBottomDp = clipBottomDp,
                    hasVideoDescendant = false, suppressVideoPunch = true,
                )
            }
            return
        }

        if (ExactPredictiveBack.ENABLED && isOutgoingPreview && pbFrame != null) {
            ensurePbRender().drawOutgoingPreview(
                canvas, scene, node, isDarkMode, xPx, yPx, wPx, hPx,
                colClipWPx, height.toFloat(), pbFrame, hasVideoDescendant,
            ) { targetCanvas ->
                drawNodeBody(
                    targetCanvas, node, wPx, hPx,
                    childrenCanCache = canCache, childCacheDepth = cacheDepth,
                    clipLeftDp = clipLeftDp, clipRightDp = clipRightDp,
                    clipTopDp = clipTopDp, clipBottomDp = clipBottomDp,
                    hasVideoDescendant = hasVideoDescendant, suppressVideoPunch = suppressVideoPunch,
                )
            }
            return
        }

        val save = canvas.save()
        if (gt != null && gt.hasNonIdentity()) {
            canvas.translate(xPx + gt.tx * density, yPx + gt.ty * density)
            if (gt.rotateDeg != 0f) canvas.rotate(gt.rotateDeg, wPx * 0.5f, hPx * 0.5f)
            if (gt.scale != 1f) canvas.scale(gt.scale, gt.scale, wPx * 0.5f, hPx * 0.5f)
            if (colClipWPx > 0f) {
                canvas.clipRect(0f, 0f, colClipWPx, hPx.coerceAtLeast(height.toFloat()))
            }
            if (gt.opacity < 0.999f && !isOverlayLeaf) {
                if (!suppressVideoPunch) {
                    if (hasVideoDescendant) invokePreLayerPunch(videoPreLayerPunch, canvas, node, wPx, hPx)
                    if (hasNativeViewDescendant) invokePreLayerPunch(nativeViewPreLayerPunch, canvas, node, wPx, hPx)
                }
                canvas.saveLayerAlpha(0f, 0f, wPx, hPx, (gt.opacity * 255f).roundToInt().coerceIn(0, 255))
            }
        } else {
            canvas.translate(xPx, yPx)
            if (colClipWPx > 0f) {
                canvas.clipRect(0f, 0f, colClipWPx, hPx.coerceAtLeast(height.toFloat()))
            }
        }
        drawNodeBody(
            canvas,
            node,
            wPx,
            hPx,
            childrenCanCache = canCache,
            childCacheDepth = cacheDepth,
            clipLeftDp = clipLeftDp,
            clipRightDp = clipRightDp,
            clipTopDp = clipTopDp,
            clipBottomDp = clipBottomDp,
            hasVideoDescendant = hasVideoDescendant,
            suppressVideoPunch = suppressVideoPunch,
        )
        canvas.restoreToCount(save)
    }

    private fun punchVideoShape(canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float) {
        if (EXACT_NATIVE_VIEWS_ENABLED && node.kind == KIND_NATIVE_VIEW) {
            val s = nativeViewPunchClipOut?.invoke(canvas, node.id, density, wPx, hPx) ?: PUNCH_SKIP_HIDDEN
            if (s == PUNCH_SKIP_HIDDEN) return
            primitives.punchClearShape(canvas, videoClearPaint(), node, wPx, hPx)
            if (s >= 0) canvas.restoreToCount(s)
            return
        }
        if (EXACT_NATIVE_VIEWS_ENABLED && node.kind == KIND_VIDEO && videoVisibleCheck?.invoke(node.id) == false) return
        primitives.punchClearShape(canvas, videoClearPaint(), node, wPx, hPx)
    }

    private fun drawNodeBody(
        canvas: Canvas,
        node: SceneNode,
        wPx: Float,
        hPx: Float,
        childrenCanCache: Boolean,
        childCacheDepth: Int = 0,
        clipLeftDp: Float = Float.NEGATIVE_INFINITY,
        clipRightDp: Float = Float.POSITIVE_INFINITY,
        clipTopDp: Float = Float.NEGATIVE_INFINITY,
        clipBottomDp: Float = Float.POSITIVE_INFINITY,
        hasVideoDescendant: Boolean = videoAncestorCheck?.invoke(node.id) == true,
        suppressVideoPunch: Boolean = false,
    ) {
        // Avoid isolating KIND_VIDEO inside saveLayerAlpha; TextureView applies effective opacity
        // directly. When an ancestor opens saveLayerAlpha around a video descendant, punch the
        // video hole on the enclosing canvas first so restoring the alpha layer does not leave
        // opaque root pixels hiding the TextureView underneath.
        val isOverlayLeaf = node.kind == KIND_VIDEO || (nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW)
        val hasNativeViewDescendant = nativeViewsEnabled && nativeViewAncestorCheck?.invoke(node.id) == true
        val alphaSave = if (node.opacity < 0.999f && !isOverlayLeaf) {
            if (!suppressVideoPunch) {
                if (hasVideoDescendant) invokePreLayerPunch(videoPreLayerPunch, canvas, node, wPx, hPx)
                if (hasNativeViewDescendant) invokePreLayerPunch(nativeViewPreLayerPunch, canvas, node, wPx, hPx)
            }
            canvas.saveLayerAlpha(0f, 0f, wPx, hPx, (node.opacity * 255f).roundToInt().coerceIn(0, 255))
        } else {
            -1
        }

        val hasRadius = node.radiusTL > 0f || node.radiusTR > 0f || node.radiusBR > 0f || node.radiusBL > 0f
        val shouldPunch = !suppressVideoPunch && wPx > 0f && hPx > 0f &&
            ((node.kind == KIND_VIDEO && renderRootOverride == 0) ||
                (nativeViewsEnabled && node.kind == KIND_NATIVE_VIEW))
        if (shouldPunch) {
            punchVideoShape(canvas, node, wPx, hPx)
        } else if ((node.bgColor != 0 || (EXACT_GRADIENTS_ENABLED && scene.gradients.hasGradient(node.id))) && wPx > 0f && hPx > 0f && !isOccludedByOpaqueChild(node, hasRadius)) {
            primitives.drawBackground(canvas, scene, node, wPx, hPx, hasRadius)
        }

        if (node.kind == KIND_IMAGE && node.imageUrl.isNotEmpty() && wPx > 0f && hPx > 0f) {
            if (node.imageUrl.startsWith("exact-vec:")) {
                primitives.drawSymbol(canvas, node, wPx, hPx, symbols, ink())
            } else {
                val requestW = if (node.animatingLayout) node.width * density else wPx
                val requestH = if (node.animatingLayout) node.height * density else hPx
                val bmp = images.getOrFetch(node.imageUrl, ceil(requestW).toInt(), ceil(requestH).toInt(), node.objectFit)
                if (bmp != null) {
                    primitives.drawFittedBitmap(canvas, bmp, node, wPx, hPx, hasRadius)
                }
            }
        }

        if (node.kind == KIND_SVG && wPx > 0f && hPx > 0f) vectors.draw(canvas, node.id, wPx, hPx, density, ink(false), ink(true))
        if (node.kind == KIND_BUTTON && wPx > 0f && hPx > 0f) {
            primitives.drawButtonCaption(canvas, scene, node, wPx, hPx, symbols, ink())
        }
        if (node.kind == KIND_TEXT && wPx > 0f) {
            // Shape at the committed width once. Only the visible bounds change on a frame.
            val textWidth = node.width * density
            val clipped = node.animatingLayout || (node.singleLine && !node.ellipsize)
            if (clipped) {
                canvas.save()
                canvas.clipRect(0f, 0f, wPx, hPx)
            }
            if (!scene.tier2.draw(canvas, node, density, isDarkMode)) {
                when {
                    INLINE_PARAGRAPHS && node.children.isNotEmpty() -> primitives.drawParagraph(canvas, scene, node, textWidth, ink())
                    node.text.isNotEmpty() -> primitives.drawTextFast(canvas, node, textWidth, ink())
                }
            }
            if (clipped) canvas.restore()
        }

        if (node.isScrollable) {
            val scSave = canvas.save()
            canvas.clipRect(0f, 0f, wPx, hPx)
            val scrollX = node.scrollX
            val scrollY = node.scrollY
            canvas.translate(-(scrollX * density).roundToInt().toFloat(), -(scrollY * density).roundToInt().toFloat())
            val visLeft = scrollX - 64f
            val visRight = scrollX + node.shownWidth + 64f
            val visTop = scrollY - 64f
            val visBottom = scrollY + hPx / density + 64f
            for (cid in node.children) {
                val child = scene.nodes[cid] ?: continue
                if (child.isCovered && !(ExactPredictiveBack.ENABLED && drawPbFrame != null && predictiveBack?.phase != ExactPredictiveBack.Phase.SETTLING_COMMIT && predictiveBack?.isIncomingNode(child.id) == true)) continue
                val cgt = gestures.transformFor(child.id)
                val cdx = scene.transforms.dx(child) + (cgt?.tx ?: 0f)
                val cdy = scene.transforms.dy(child) + (cgt?.ty ?: 0f)
                val ch = cgt.heightOr(child.shownHeight)
                val nvBranch = nativeViewsEnabled && nativeViewAncestorCheck?.invoke(child.id) == true
                if (!nvBranch && !isRotatedOverlayChild(child, cgt) && child.canCull(scene, cgt) && (child.shownX + cdx + child.shownWidth < visLeft ||
                    child.shownX + cdx > visRight || child.shownY + cdy + ch < visTop || child.shownY + cdy > visBottom)) continue
                val invCull = EXACT_NATIVE_VIEWS_ENABLED && cgt != null && (cgt.rotateDeg != 0f || cgt.scale != 1f)
                drawNode(
                    canvas,
                    child,
                    canCache = true,
                    cacheDepth = 0,
                    clipLeftDp = if (invCull) Float.NEGATIVE_INFINITY else visLeft - (child.shownX + cdx),
                    clipRightDp = if (invCull) Float.POSITIVE_INFINITY else visRight - (child.shownX + cdx),
                    clipTopDp = if (invCull) Float.NEGATIVE_INFINITY else visTop - (child.shownY + cdy),
                    clipBottomDp = if (invCull) Float.POSITIVE_INFINITY else visBottom - (child.shownY + cdy),
                    suppressVideoPunch = suppressVideoPunch,
                )
            }
            canvas.restoreToCount(scSave)

            if (node.id == activeScrollId &&
                drawOverscrollEdges(canvas, wPx, hPx, topEdge, bottomEdge, leftEdge, rightEdge)
            ) {
                postInvalidateOnAnimation()
            }
        } else if (node.children.isNotEmpty() && node.kind != KIND_SVG) {
            val clipSave = if (node.clipEnabled) {
                canvas.save().also {
                    canvas.clipRect(
                        node.clipX * density,
                        node.clipY * density,
                        (node.clipX + node.clipW) * density,
                        (node.clipY + node.clipH) * density,
                    )
                }
            } else {
                -1
            }
            val cullX = clipLeftDp.isFinite() && clipRightDp.isFinite()
            val cullY = clipTopDp.isFinite() && clipBottomDp.isFinite()
            for (cid in node.children) {
                val child = scene.nodes[cid] ?: continue
                val cgt = gestures.transformFor(child.id)
                val cdx = scene.transforms.dx(child) + (cgt?.tx ?: 0f)
                val cdy = scene.transforms.dy(child) + (cgt?.ty ?: 0f)
                val ch = cgt.heightOr(child.shownHeight)
                val nvBranch = nativeViewsEnabled && nativeViewAncestorCheck?.invoke(child.id) == true
                if (!nvBranch && !isRotatedOverlayChild(child, cgt) && child.canCull(scene, cgt) && ((cullX && (child.shownX + cdx + child.shownWidth < clipLeftDp || child.shownX + cdx > clipRightDp)) ||
                    (cullY && (child.shownY + cdy + ch < clipTopDp || child.shownY + cdy > clipBottomDp)))) continue
                val invCull = EXACT_NATIVE_VIEWS_ENABLED && cgt != null && (cgt.rotateDeg != 0f || cgt.scale != 1f)
                drawNode(
                    canvas,
                    child,
                    canCache = childrenCanCache,
                    cacheDepth = childCacheDepth,
                    clipLeftDp = if (cullX && !invCull) clipLeftDp - (child.shownX + cdx) else Float.NEGATIVE_INFINITY,
                    clipRightDp = if (cullX && !invCull) clipRightDp - (child.shownX + cdx) else Float.POSITIVE_INFINITY,
                    clipTopDp = if (cullY && !invCull) clipTopDp - (child.shownY + cdy) else Float.NEGATIVE_INFINITY,
                    clipBottomDp = if (cullY && !invCull) clipBottomDp - (child.shownY + cdy) else Float.POSITIVE_INFINITY,
                    suppressVideoPunch = suppressVideoPunch,
                )
            }
            if (clipSave >= 0) canvas.restoreToCount(clipSave)
        }

        if (!nativeViewsEnabled || node.kind != KIND_NATIVE_VIEW) {
            primitives.drawBorders(canvas, node, wPx, hPx, hasRadius)
        }

        if (alphaSave >= 0) canvas.restoreToCount(alphaSave)
    }

    private fun invokePreLayerPunch(
        punch: NativeViewPreLayerPunch?, canvas: Canvas, node: SceneNode, wPx: Float, hPx: Float,
    ) {
        punch?.invoke(
            canvas, node, wPx, hPx, density, height.toFloat(),
            gestures.hiddenReorderRowId, gestures::transformFor, ::punchVideoShape,
        )
    }

    private fun isPointOverContractOverlay(event: MotionEvent): Boolean {
        if (!nativeViewsEnabled || density <= 0f) return false
        if (event.actionMasked == MotionEvent.ACTION_HOVER_EXIT) return false
        val hits = hitTest(event.x / density, event.y / density)
        return hits.nativeViewId == 0 && hits.hitAny
    }

    override fun dispatchHoverEvent(event: MotionEvent): Boolean {
        if (EXACT_VIDEO_CONTROLS_ENABLED && ax.isTouchExplorationActive() &&
            event.actionMasked != MotionEvent.ACTION_HOVER_EXIT
        ) {
            val hit = hitTest(event.x / density, event.y / density)
            if (hit.videoTap != null || hit.nativeViewId != 0 && scene.videoControls?.invoke(hit.nativeViewId) != null) return false
        }
        if (ax.dispatchHoverEvent(event)) return true
        if (EXACT_NATIVE_VIEWS_ENABLED && ax.lastHoverWasNativePassthrough) return false
        if (super.dispatchHoverEvent(event)) return true
        if (EXACT_NATIVE_VIEWS_ENABLED && ax.isTouchExplorationActive() && event.isFromSource(InputDevice.SOURCE_TOUCHSCREEN)) return false
        return EXACT_NATIVE_VIEWS_ENABLED && isPointOverContractOverlay(event)
    }

    internal fun handleNativeGenericMotion(event: MotionEvent): Boolean {
        val a = event.actionMasked
        if (a == MotionEvent.ACTION_HOVER_ENTER || a == MotionEvent.ACTION_HOVER_MOVE || a == MotionEvent.ACTION_HOVER_EXIT) {
            return false
        }
        return isPointOverContractOverlay(event)
    }

    private fun releaseVelocityTracker() {
        velocityTracker?.recycle()
        velocityTracker = null
    }

    override fun onTouchEvent(event: MotionEvent): Boolean = handleTouch(event, null)

    internal fun handleTouch(event: MotionEvent, fieldHit: CanvasHitResult?): Boolean {
        if (ExactPredictiveBack.ENABLED) {
            val action = event.actionMasked
            if (swallowingTouchForPredictiveBack) {
                if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                    swallowingTouchForPredictiveBack = false
                }
                return true
            }
            val pb = predictiveBack
            if (pb != null && pb.isActive && action != MotionEvent.ACTION_CANCEL) {
                if ((pb.phase == ExactPredictiveBack.Phase.SETTLING_CANCEL ||
                        pb.phase == ExactPredictiveBack.Phase.SETTLING_COMMIT) &&
                    action == MotionEvent.ACTION_DOWN
                ) {
                    cancelPredictiveBackImmediate()
                } else {
                    if (action == MotionEvent.ACTION_DOWN) {
                        swallowingTouchForPredictiveBack = true
                    }
                    return true
                }
            }
        }
        (velocityTracker ?: VelocityTracker.obtain().also { velocityTracker = it }).addMovement(event)

        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                stopScroll()
                downX = event.x
                downY = event.y
                lastX = event.x
                lastY = event.y
                dragging = false
                activeScrollAxis = SCROLL_AXIS_NONE
                val hitX = event.x / density
                val hitY = event.y / density
                val hits = fieldHit ?: hitTest(hitX, hitY)
                if ((nativeViewsEnabled || EXACT_VIDEO_CONTROLS_ENABLED) && !handlingNativeHandoff && hits.nativeViewId != 0) {
                    downTargetId = 0
                    downTargetGen = 0
                    activeScrollId = 0
                    downHit = null
                    releaseVelocityTracker()
                    return false
                }
                downTargetId = hits.pressableId
                downTargetGen = hits.pressableGen
                downTargetRev = scene.revision
                activeScrollId = hits.scrollId
                downHit = hits
                if (passThroughUnclaimedTouches && downTargetId == 0 && activeScrollId == 0 && hits.gestureChain().isEmpty() &&
                    !(nativeViewsEnabled && hits.hitAny && hasVisibleNativeViewAt?.invoke(event.x, event.y) == true)
                ) {
                    releaseVelocityTracker()
                    return false
                }
                if (gestures.hasGestures()) {
                    gestures.onTouchEvent(event, hits.gestureChain(), hits.scrollId)
                }
                val pressed = scene.nodes[downTargetId]
                if (downTargetId != 0 && pressed != null && hits.pressableW > 0f && hits.pressableH > 0f &&
                    (!EXACT_VIDEO_CONTROLS_ENABLED || hits.videoTap == null)
                ) {
                    rippleNodeId = downTargetId
                    rippleNodeGen = downTargetGen
                    rippleCorners[0] = pressed.radiusTL * density
                    rippleCorners[1] = pressed.radiusTR * density
                    rippleCorners[2] = pressed.radiusBR * density
                    rippleCorners[3] = pressed.radiusBL * density
                    ripple.press(
                        hits.pressableTouchX * density,
                        hits.pressableTouchY * density,
                        hits.pressableX * density,
                        hits.pressableY * density,
                        hits.pressableW * density,
                        hits.pressableH * density,
                        rippleCorners,
                        primitives.contentColour(scene, pressed, ink()),
                        transform = gestures.transformFor(downTargetId),
                        inScroller = activeScrollId != 0,
                    )
                }
                return true
            }
            MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_POINTER_UP -> {
                if (gestures.hasGestures()) {
                    val decision = gestures.onTouchEvent(event, SceneNode.EMPTY_INTS, activeScrollId)
                    if (decision == GestureController.TouchDecision.CLAIMED) {
                        if (LIST_PLACEMENT) scene.placements.rest(scene, activeScrollId, downHit)
                        dragging = false
                        cancelActivePress()
                    }
                }
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                if (gestures.hasGestures()) {
                    val decision = gestures.onTouchEvent(event, SceneNode.EMPTY_INTS, activeScrollId)
                    if (decision == GestureController.TouchDecision.CLAIMED) {
                        if (LIST_PLACEMENT) scene.placements.rest(scene, activeScrollId, downHit)
                        dragging = false
                        cancelActivePress()
                        lastX = event.x
                        lastY = event.y
                        return true
                    }
                }
                val dxPx = event.x - lastX
                val dyPx = event.y - lastY
                val totalDx = abs(event.x - downX)
                val totalDy = abs(event.y - downY)
                if (!dragging && exceededTouchSlop(totalDx, totalDy, touchSlop.toFloat())) {
                    val lock = downHit?.choose(scene, totalDx, totalDy) ?: ScrollAxisLock(0, SCROLL_AXIS_NONE)
                    if (gestures.reserveNamedPan(totalDx, totalDy, lock.nodeId != 0)) {
                        cancelActivePress()
                        return true
                    }
                    if (lock.nodeId != 0) {
                        activeScrollId = lock.nodeId
                        activeScrollAxis = lock.axis
                        if (LIST_PLACEMENT && lock.axis == SCROLL_AXIS_Y) {
                            downHit?.let { scene.placements.begin(scene, activeScrollId, it) }
                        }
                    }
                    dragging = true
                    cancelActivePress()
                }
                if (dragging && activeScrollId != 0 && activeScrollAxis != SCROLL_AXIS_NONE) {
                    val node = scene.nodes[activeScrollId]
                    if (node != null) {
                        if (activeScrollAxis == SCROLL_AXIS_X) {
                            val prev = node.scrollX
                            val next = (prev - dxPx / density).coerceIn(0f, node.maxScrollX)
                            if (next != prev) {
                                val report = node.moveScroll(next, node.scrollY)
                                scrolledLocally(node)
                                if (report) maybeReportScroll(node, force = false)
                                reportVelocity(abs(dxPx) * 60f)
                                invalidate()
                            } else if (dxPx > 0 && prev <= 0f) {
                                leftEdge.onPull(dxPx / width.coerceAtLeast(1))
                                invalidate()
                            } else if (dxPx < 0 && prev >= node.maxScrollX) {
                                rightEdge.onPull(-dxPx / width.coerceAtLeast(1))
                                invalidate()
                            }
                        } else {
                            val prev = node.scrollY
                            val next = (prev - dyPx / density).coerceIn(0f, node.maxScrollY)
                            if (next != prev) {
                                val report = node.moveScroll(node.scrollX, next)
                                scrolledLocally(node)
                                if (report) maybeReportScroll(node, force = false)
                                reportVelocity(abs(dyPx) * 60f)
                                invalidate()
                            } else if (dyPx > 0 && prev <= 0f) {
                                topEdge.onPull(dyPx / height.coerceAtLeast(1))
                                invalidate()
                            } else if (dyPx < 0 && prev >= node.maxScrollY) {
                                bottomEdge.onPull(-dyPx / height.coerceAtLeast(1))
                                invalidate()
                            }
                        }
                    }
                }
                lastX = event.x
                lastY = event.y
                return true
            }
            MotionEvent.ACTION_UP -> {
                val video = if (EXACT_VIDEO_CONTROLS_ENABLED) downHit?.videoTap else null
                if (gestures.hasGestures()) {
                    val decision = gestures.onTouchEvent(event, SceneNode.EMPTY_INTS, activeScrollId)
                    if (decision == GestureController.TouchDecision.CLAIMED) {
                        if (LIST_PLACEMENT) scene.placements.rest(scene, activeScrollId, downHit)
                        dragging = false
                        cancelActivePress()
                        releaseVelocityTracker()
                        return true
                    }
                }
                if (dragging && activeScrollId != 0 && activeScrollAxis != SCROLL_AXIS_NONE) {
                    releaseEdges()
                    velocityTracker?.computeCurrentVelocity(1000, maxFlingVel.toFloat())
                    val node = scene.nodes[activeScrollId]
                    val across = activeScrollAxis == SCROLL_AXIS_X
                    val velocity = velocityTracker?.let { if (across) -it.xVelocity else -it.yVelocity } ?: 0f
                    if (node != null && scroller.releaseScroll(scene, node, across, velocity, minFlingVel, density)) {
                        flinging = true
                        flingGeneration = node.generation
                        reportVelocity(velocity)
                        postOnAnimation(flingRunnable)
                    } else {
                        reportVelocity(0f)
                        flushDeferredScroll()
                    }
                } else if (shouldFirePressOnUp(
                        dragging = dragging,
                        downTargetId = downTargetId,
                        downTargetGen = downTargetGen,
                        scene = scene,
                        downX = downX,
                        downY = downY,
                        upX = event.x,
                        upY = event.y,
                        touchSlopPx = touchSlop.toFloat(),
                        videoTap = video,
                    )
                ) {
                    if (video != null) {
                        video.tap()
                    } else {
                        ripple.release()
                        onPress(downTargetRev, downTargetId, downTargetGen)
                    }
                } else if (downTargetId != 0 && rippleNodeId == downTargetId) {
                    clearPressRipple()
                }
                if (LIST_PLACEMENT && !flinging) scene.placements.rest(scene, activeScrollId, downHit)
                dragging = false
                if (!flinging) activeScrollAxis = SCROLL_AXIS_NONE
                if (!LIST_PLACEMENT || !flinging) downHit = null
                downTargetId = 0
                downTargetGen = 0
                releaseVelocityTracker()
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                if (gestures.hasGestures()) {
                    gestures.onTouchEvent(event, SceneNode.EMPTY_INTS, activeScrollId)
                }
                if (LIST_PLACEMENT && !flinging) scene.placements.rest(scene, activeScrollId, downHit)
                dragging = false
                activeScrollAxis = SCROLL_AXIS_NONE
                if (!LIST_PLACEMENT || !flinging) downHit = null
                cancelActivePress()
                releaseEdges()
                reportVelocity(0f)
                flushDeferredScroll()
                releaseVelocityTracker()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    private fun hitTest(xDp: Float, yDp: Float): CanvasHitResult =
        hitTestScene(
            scene,
            renderRootOverride,
            gestures::transformFor,
            xDp,
            yDp,
            nativeViewsEnabled,
            gestures.hiddenReorderRowId,
        )

    fun enableImmediateLiveAnnouncements() = ax.enableImmediateLiveAnnouncements()

    fun syncAccessibilityTrackingBeforeDelta() = ax.syncTrackingBeforeDelta()

    fun onSurfaceActivityChanged(active: Boolean) {
        ax.onSurfaceActivityChanged(active)
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        ax.onSurfaceVisibilityChanged(visibility == VISIBLE)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        if (ExactPredictiveBack.ENABLED && (w != oldw || h != oldh)) {
            pbRender?.discardExitSnapshot()
            if (predictiveBack?.isActive == true) notifyPredictiveBackTransform()
        }
        if ((w != oldw || h != oldh) && w > 0 && h > 0) {
            ax.onVisibilityGeometryChanged()
            if ((EXACT_NATIVE_VIEWS_ENABLED && nativeViewsEnabled) || videoTransformListener != null) {
                post { gestures.onTransformUpdated?.invoke() }
            }
        }
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        if (changed) ax.markGeometryStale()
        if (right > left && bottom > top) {
            ax.onLaidOut()
        }
    }

    override fun onDetachedFromWindow() {
        if (LIST_PLACEMENT) cancelActiveInteractionForPredictiveBack()
        if (ExactPredictiveBack.ENABLED) cancelPredictiveBackImmediate(clearGestureFence = true)
        clearPressRipple()
        ax.detach()
        super.onDetachedFromWindow()
        symbols.clear()
    }

    override fun getAccessibilityNodeProvider(): AccessibilityNodeProvider = ax

    internal fun focusedAccessibilityTarget(): Long = ax.focusedTarget()

    internal fun restoreAccessibilityTarget(packed: Long): Boolean = ax.restoreFocusTarget(packed)

    internal fun exportAccessibilityLiveState(): CanvasAccessibility.SavedLiveTrackingState = ax.exportLiveState()

    internal fun importAccessibilityLiveState(state: CanvasAccessibility.SavedLiveTrackingState?) = ax.importLiveState(state)

    internal data class ScrollAxisLock(val nodeId: Int, val axis: Int)
    internal data class ScrollStepResult(val nextX: Float, val nextY: Float)

    internal companion object {
        private const val MAX_RENDER_NODE_PX = 4096f
        internal const val PUNCH_SKIP_HIDDEN = -2
        const val SCROLL_AXIS_NONE = 0
        const val SCROLL_AXIS_Y = 1
        const val SCROLL_AXIS_X = 2

        fun exceededTouchSlop(totalDxPx: Float, totalDyPx: Float, touchSlopPx: Float): Boolean =
            totalDxPx * totalDxPx + totalDyPx * totalDyPx > touchSlopPx * touchSlopPx

        fun isUnboundedQuiet(quietLo: Float, quietHi: Float): Boolean =
            quietLo == Float.NEGATIVE_INFINITY && quietHi == Float.POSITIVE_INFINITY

        fun shouldWakeForScroll(y: Float, quietLo: Float, quietHi: Float, force: Boolean): Boolean =
            !isUnboundedQuiet(quietLo, quietHi) && (force || y < quietLo || y > quietHi)

        fun isRippleTargetLive(scene: SceneState, nodeId: Int, generation: Int, rootOverride: Int = 0): Boolean =
            isCanvasTargetLive(scene, nodeId, generation, rootOverride)

        fun pickScrollAxisLock(
            scene: SceneState, scrollChain: IntArray, fallbackScrollId: Int, totalDxPx: Float, totalDyPx: Float,
        ): ScrollAxisLock = pickCanvasScrollAxisLock(scene, scrollChain, fallbackScrollId, totalDxPx, totalDyPx)

        fun accessibilityScrollAxis(node: SceneNode, forward: Boolean, axis: Int): Int =
            computeCanvasAccessibilityScrollAxis(node, forward, axis)

        fun computeAccessibilityScrollStep(node: SceneNode, forward: Boolean, axis: Int = SCROLL_AXIS_NONE): ScrollStepResult? =
            computeCanvasAccessibilityScrollStep(node, forward, axis)
    }
}
