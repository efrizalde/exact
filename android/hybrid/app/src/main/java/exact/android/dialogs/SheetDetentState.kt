package exact.android

import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.app.Activity
import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowInsets
import android.view.animation.DecelerateInterpolator
import android.widget.FrameLayout
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.min
import kotlin.math.roundToInt

internal const val GRABBER_AUTO: Int = 0
internal const val GRABBER_VISIBLE: Int = 1
internal const val GRABBER_HIDDEN: Int = 2

/**
 * Parsed `navigationDetent` height stop for Android custom `<dialog>` sheets (`kind == 1`),
 * matching `kernel/schema/src/detents.rs` and `apple/swift/Dialogs.swift` (`P11`).
 */
internal sealed class SheetDetent {
    object Medium : SheetDetent() {
        override fun toString(): String = "medium"
    }

    object Large : SheetDetent() {
        override fun toString(): String = "large"
    }

    object FitContent : SheetDetent() {
        override fun toString(): String = "fit-content"
    }

    data class Fraction(val percent: Double) : SheetDetent()

    data class Points(val dp: Double) : SheetDetent()
}

internal fun isGrabberVisible(grabberMode: Int, detentCount: Int): Boolean =
    grabberMode == GRABBER_VISIBLE || (grabberMode == GRABBER_AUTO && detentCount > 1)

internal fun grabberPillArgb(onSurfaceArgb: Int): Int =
    (onSurfaceArgb and 0x00FFFFFF) or 0x66000000

/**
 * Resolve available sheet height in pixels, preferring laid-out backdrop bounds, then the host
 * window bounds minus system-bar and IME insets, and finally display height minus insets so
 * first presentation never sizes against raw full-screen display height including system bars.
 */
internal fun resolveSheetAvailableHeightPx(
    backdropHeightPx: Int,
    backdropPaddingTopPx: Int,
    backdropPaddingBottomPx: Int,
    hostHeightPx: Int,
    hostInsetTopPx: Int,
    hostInsetBottomPx: Int,
    displayHeightPx: Int,
): Int = when {
    backdropHeightPx > 0 ->
        (backdropHeightPx - backdropPaddingTopPx - backdropPaddingBottomPx).coerceAtLeast(1)
    hostHeightPx > 0 ->
        (hostHeightPx - hostInsetTopPx - hostInsetBottomPx).coerceAtLeast(1)
    else ->
        (displayHeightPx - hostInsetTopPx - hostInsetBottomPx).coerceAtLeast(1)
}

internal fun resolveSheetAvailableWidthPx(
    backdropWidthPx: Int,
    backdropPaddingLeftPx: Int,
    backdropPaddingRightPx: Int,
    hostWidthPx: Int,
    hostInsetLeftPx: Int,
    hostInsetRightPx: Int,
    displayWidthPx: Int,
): Int = when {
    backdropWidthPx > 0 ->
        (backdropWidthPx - backdropPaddingLeftPx - backdropPaddingRightPx).coerceAtLeast(1)
    hostWidthPx > 0 ->
        (hostWidthPx - hostInsetLeftPx - hostInsetRightPx).coerceAtLeast(1)
    else ->
        (displayWidthPx - hostInsetLeftPx - hostInsetRightPx).coerceAtLeast(1)
}

internal fun shouldResyncSheetAfterLayout(
    availW: Int,
    availH: Int,
    lastAvailW: Int,
    lastAvailH: Int,
): Boolean = availW != lastAvailW || availH != lastAvailH

internal fun readHostSheetBoundsAndInsets(
    activity: Activity,
    backdrop: FrameLayout?,
    backdropInsetsApplied: Boolean,
): IntArray {
    // Returns [hostW, hostH, insetL, insetT, insetR, insetB].
    val decor = activity.window?.decorView
    var hostW = decor?.width ?: 0
    var hostH = decor?.height ?: 0
    var insetL = 0
    var insetT = 0
    var insetR = 0
    var insetB = 0
    if (Build.VERSION.SDK_INT >= 30) {
        val wm = activity.windowManager.currentWindowMetrics
        if (hostW <= 0) hostW = wm.bounds.width()
        if (hostH <= 0) hostH = wm.bounds.height()
        val insets = backdrop?.rootWindowInsets ?: decor?.rootWindowInsets ?: wm.windowInsets
        val sys = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
        insetL = sys.left
        insetT = sys.top
        insetR = sys.right
        insetB = sys.bottom
    } else {
        val insets = backdrop?.rootWindowInsets ?: decor?.rootWindowInsets
        if (insets != null) {
            @Suppress("DEPRECATION")
            run {
                insetL = insets.systemWindowInsetLeft
                insetT = insets.systemWindowInsetTop
                insetR = insets.systemWindowInsetRight
                insetB = insets.systemWindowInsetBottom
            }
        }
    }
    if (backdrop != null && backdropInsetsApplied) {
        insetL = backdrop.paddingLeft
        insetT = backdrop.paddingTop
        insetR = backdrop.paddingRight
        insetB = backdrop.paddingBottom
    }
    return intArrayOf(hostW, hostH, insetL, insetT, insetR, insetB)
}

/**
 * Pure settle-animation state tracker so a scene revision updating sheet height cancels any
 * in-flight detent settle animator before it can overwrite the new target with stale frames.
 */
internal class SheetSettleAnimationController {
    var isAnimating: Boolean = false
        private set
    var targetHeightPx: Int = -1
        private set

    fun begin(currentHeightPx: Int, targetPx: Int, animatorsEnabled: Boolean): Boolean {
        cancel()
        if (currentHeightPx == targetPx || !animatorsEnabled) return false
        isAnimating = true
        targetHeightPx = targetPx
        return true
    }

    fun isAnimatingTo(targetPx: Int): Boolean = isAnimating && targetHeightPx == targetPx

    fun shouldCancelForTarget(
        desiredHeightPx: Int,
        detentsChanged: Boolean,
        isDragging: Boolean,
    ): Boolean {
        if (!isAnimating) return false
        if (detentsChanged) return true
        if (isDragging) return false
        return targetHeightPx != desiredHeightPx
    }

    fun finish() {
        isAnimating = false
        targetHeightPx = -1
    }

    fun cancel(): Boolean {
        val was = isAnimating
        isAnimating = false
        targetHeightPx = -1
        return was
    }
}

private fun parseStrictDouble(text: String): Double? {
    if (text.isEmpty()) return null
    val first = text[0]
    val last = text[text.length - 1]
    if (first <= ' ' || last <= ' ') return null
    if (last == 'f' || last == 'F' || last == 'd' || last == 'D') return null
    if (text.contains('x') || text.contains('X')) return null
    return text.toDoubleOrNull()
}

/**
 * Parse and validate a space-separated `navigationDetent` list using the exact ascending-order
 * rules from `kernel/schema/src/detents.rs`. An empty list resolves to `[SheetDetent.FitContent]`.
 */
internal fun parseSheetDetents(raw: String): List<SheetDetent> {
    val words = raw.split(' ').filter { it.isNotEmpty() }
    if (words.isEmpty()) return listOf(SheetDetent.FitContent)
    if (words.contains("fit-content") &&
        !(words.size == 1 && words[0] == "fit-content") &&
        !(words.size == 2 && words[0] == "fit-content" && words[1] == "large")
    ) {
        throw IllegalArgumentException("invalid navigationDetent fit-content list: $raw")
    }
    val out = ArrayList<SheetDetent>(words.size)
    var lastKindShare: Boolean? = null
    var lastHeight = 0.0
    var sawLarge = false

    fun recordOrdered(share: Boolean, height: Double, word: String) {
        if (lastKindShare != null && (lastKindShare != share || height <= lastHeight)) {
            throw IllegalArgumentException("invalid navigationDetent order: $word")
        }
        lastKindShare = share
        lastHeight = height
    }

    for (word in words) {
        if (sawLarge) {
            throw IllegalArgumentException("invalid navigationDetent order: $word")
        }
        when (word) {
            "large" -> {
                sawLarge = true
                out.add(SheetDetent.Large)
            }
            "fit-content" -> {
                out.add(SheetDetent.FitContent)
            }
            "medium" -> {
                recordOrdered(true, 50.0, word)
                out.add(SheetDetent.Medium)
            }
            else -> if (word.endsWith("%")) {
                val p = parseStrictDouble(word.substring(0, word.length - 1))
                    ?: throw IllegalArgumentException("invalid navigationDetent percent: $word")
                if (!p.isFinite() || p <= 0.0 || p > 100.0) {
                    throw IllegalArgumentException("invalid navigationDetent percent: $word")
                }
                if (p >= 100.0) {
                    sawLarge = true
                    out.add(SheetDetent.Fraction(100.0))
                } else {
                    recordOrdered(true, p, word)
                    out.add(SheetDetent.Fraction(p))
                }
            } else {
                val dp = parseStrictDouble(word)
                    ?: throw IllegalArgumentException("invalid navigationDetent height: $word")
                if (!dp.isFinite() || dp <= 0.0) {
                    throw IllegalArgumentException("invalid navigationDetent height: $word")
                }
                recordOrdered(false, dp, word)
                out.add(SheetDetent.Points(dp))
            }
        }
    }
    return out
}

internal fun resolveDetentHeightPx(
    detent: SheetDetent,
    contentHeightDp: Float,
    availHeightPx: Int,
    density: Float,
    implicitDefault: Boolean = false,
): Int {
    val maxH = availHeightPx.coerceAtLeast(1)
    return when (detent) {
        SheetDetent.Medium -> (maxH * 0.5).roundToInt().coerceIn(1, maxH)
        SheetDetent.Large -> maxH
        SheetDetent.FitContent -> {
            if (contentHeightDp > 0f && contentHeightDp.isFinite()) {
                ceil(contentHeightDp * density).toInt().coerceIn(1, maxH)
            } else if (implicitDefault) {
                (maxH * 0.5).roundToInt().coerceIn(1, maxH)
            } else {
                maxH
            }
        }
        is SheetDetent.Fraction -> (maxH * (detent.percent / 100.0)).roundToInt().coerceIn(1, maxH)
        is SheetDetent.Points -> ceil(detent.dp * density).toInt().coerceIn(1, maxH)
    }
}

internal fun clampDragHeightPx(
    rawHeightPx: Int,
    stopsPx: IntArray,
    canDismiss: Boolean,
    availHeightPx: Int,
    density: Float,
): Int {
    val maxAvail = availHeightPx.coerceAtLeast(1)
    if (stopsPx.isEmpty()) return rawHeightPx.coerceIn(1, maxAvail)
    val minStop = stopsPx[0]
    val maxStop = stopsPx[stopsPx.lastIndex]
    return when {
        rawHeightPx > maxStop -> {
            val extra = ((rawHeightPx - maxStop) * 0.2f).roundToInt()
            min(maxAvail, maxStop + extra).coerceAtLeast(1)
        }
        rawHeightPx < minStop -> if (canDismiss) {
            // Leave room to drag below the half-height dismissal threshold even on a short sheet.
            val floor = min((32f * density).roundToInt(), minStop / 3)
            rawHeightPx.coerceIn(floor.coerceIn(1, maxAvail), maxAvail)
        } else {
            val resist = ((minStop - rawHeightPx) * 0.25f).roundToInt()
            val floor = (minStop - (36f * density).roundToInt()).coerceAtLeast(1)
            (minStop - resist).coerceIn(floor, minStop)
        }
        else -> rawHeightPx.coerceIn(1, maxAvail)
    }
}

/**
 * Pure per-sheet detent and grabber state machine (`P9`, `P12`).
 * Preserves the user's selected detent across unrelated scene revisions and updates cleanly
 * when `navigationDetent` or `navigationGrabber` bindings change while the sheet is open.
 */
internal class SheetDetentState {
    private var appliedRaw: String? = null
    var detents: List<SheetDetent> = listOf(SheetDetent.FitContent)
        private set
    var implicitDefault: Boolean = true
        private set
    var selectedIndex: Int = 0
        private set
    var grabberMode: Int = GRABBER_AUTO
        private set

    val grabberVisible: Boolean
        get() = isGrabberVisible(grabberMode, detents.size)

    val canDragDetents: Boolean
        get() = detents.size > 1

    fun sync(detentsRaw: String, grabber: Int): Boolean {
        val prevGrabberVisible = grabberVisible
        val prevGrabberMode = grabberMode
        grabberMode = grabber.coerceIn(GRABBER_AUTO, GRABBER_HIDDEN)
        var changed = grabberMode != prevGrabberMode || grabberVisible != prevGrabberVisible
        if (appliedRaw != detentsRaw) {
            val prevSelected = detents.getOrNull(selectedIndex)
            val parsed = parseSheetDetents(detentsRaw)
            implicitDefault = detentsRaw.isBlank()
            detents = parsed
            val preservedIdx = if (appliedRaw != null && prevSelected != null) {
                parsed.indexOf(prevSelected)
            } else {
                -1
            }
            selectedIndex = if (preservedIdx >= 0) preservedIdx else 0
            appliedRaw = detentsRaw
            changed = true
        } else if (selectedIndex !in detents.indices) {
            selectedIndex = 0
            changed = true
        }
        return changed
    }

    fun resolveStopsPx(contentHeightDp: Float, availHeightPx: Int, density: Float): IntArray =
        IntArray(detents.size) { i ->
            resolveDetentHeightPx(detents[i], contentHeightDp, availHeightPx, density, implicitDefault)
        }

    fun currentHeightPx(contentHeightDp: Float, availHeightPx: Int, density: Float): Int {
        val detent = detents.getOrElse(selectedIndex) { SheetDetent.FitContent }
        return resolveDetentHeightPx(detent, contentHeightDp, availHeightPx, density, implicitDefault)
    }

    fun selectIndex(index: Int): Boolean {
        if (detents.isEmpty()) return false
        val clamped = index.coerceIn(0, detents.lastIndex)
        if (clamped == selectedIndex) return false
        selectedIndex = clamped
        return true
    }

    fun canCycle(contentHeightDp: Float, availHeightPx: Int, density: Float): Boolean {
        // Detents are ordered. Capping or rounding can make several resolve to one height.
        fun height(stop: SheetDetent) = resolveDetentHeightPx(stop, contentHeightDp, availHeightPx, density, implicitDefault)
        return detents.size > 1 && height(detents.first()) != height(detents.last())
    }

    fun cycleNext(stopsPx: IntArray): Boolean {
        val current = stopsPx.getOrNull(selectedIndex) ?: return false
        for (step in 1 until stopsPx.size) {
            val next = (selectedIndex + step) % stopsPx.size
            if (stopsPx[next] != current) return selectIndex(next)
        }
        return false
    }

    /**
     * Resolve drag release against [stopsPx]:
     * - Returns `-1` when dragged past the dismiss threshold with [canDismiss] enabled.
     * - Otherwise updates [selectedIndex] to the settled detent stop and returns that index.
     */
    fun settleDrag(
        currentHeightPx: Int,
        stopsPx: IntArray,
        velocityYPxPerSec: Float,
        density: Float,
        canDismiss: Boolean,
    ): Int {
        if (stopsPx.isEmpty()) return 0
        val minStop = stopsPx[0]
        val dismissThresholdPx = (minStop - (72f * density).roundToInt()).coerceAtLeast(minStop / 2)
        val fastFlingDown = velocityYPxPerSec >= 900f * density
        val fastFlingUp = velocityYPxPerSec <= -900f * density

        if (canDismiss &&
            (currentHeightPx < dismissThresholdPx ||
                (fastFlingDown && currentHeightPx < minStop - (16f * density).roundToInt()))
        ) {
            return -1
        }
        if (stopsPx.size == 1) {
            selectedIndex = 0
            return 0
        }
        val stepBiasPx = (8f * density).roundToInt()
        val targetIndex = when {
            fastFlingUp -> {
                val next = stopsPx.indexOfFirst { it > currentHeightPx + stepBiasPx }
                if (next >= 0) next else stopsPx.lastIndex
            }
            fastFlingDown -> {
                val prev = stopsPx.indexOfLast { it < currentHeightPx - stepBiasPx }
                if (prev >= 0) prev else 0
            }
            else -> {
                var bestIdx = 0
                var bestDist = abs(stopsPx[0] - currentHeightPx)
                for (i in 1 until stopsPx.size) {
                    val dist = abs(stopsPx[i] - currentHeightPx)
                    if (dist < bestDist) {
                        bestDist = dist
                        bestIdx = i
                    }
                }
                bestIdx
            }
        }
        if (stopsPx.getOrNull(selectedIndex) == stopsPx[targetIndex]) return selectedIndex
        selectedIndex = targetIndex
        return targetIndex
    }
}

/**
 * Modal sheet card container hosting an optional top drag handle pill and interactive
 * detent-stop resizing while keeping the sheet canvas, fields, and native views aligned at `(0, 0)`.
 */
internal class SheetCardLayout(
    context: Context,
    private val detentState: SheetDetentState?,
    private val canDrag: () -> Boolean,
    private val canDismiss: () -> Boolean,
    private val isBlockedByPredictiveBack: () -> Boolean,
    private val resolveStopsPx: () -> IntArray,
    private val availableHeightPx: () -> Int,
    private val onApplyHeightPx: (Int) -> Unit,
    private val onDragDismiss: () -> Unit,
) : FrameLayout(context) {
    // Intercept a header drag before a field can hand the same move to the canvas.
    val content = FieldScrollLayout(context)
    private val density: Float = context.resources.displayMetrics.density
    private val touchSlop: Float = ViewConfiguration.get(context).scaledTouchSlop.toFloat()
    private val topDragBandPx: Float = 36f * density
    private val grabberPillDrawable = GradientDrawable().apply {
        cornerRadius = 2f * density
    }
    private val grabberPill = View(context).apply {
        background = grabberPillDrawable
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    private val grabberContainer = FrameLayout(context).apply {
        visibility = View.GONE
        addView(
            grabberPill,
            LayoutParams(
                (32f * density).roundToInt(),
                (4f * density).roundToInt(),
                Gravity.TOP or Gravity.CENTER_HORIZONTAL,
            ).apply {
                topMargin = (8f * density).roundToInt()
            },
        )
        setOnClickListener {
            if (detentState?.cycleNext(resolveStopsPx()) == true) {
                animateToSelectedDetent()
            }
        }
    }

    private var lastGrabberVisible: Boolean = false
    private var lastGrabberArgb: Int = Int.MIN_VALUE
    private var lastGrabberCanCycle: Boolean = false
    private val settleAnim = SheetSettleAnimationController()
    private var heightAnimator: ValueAnimator? = null
    private var activePointerId: Int = MotionEvent.INVALID_POINTER_ID
    private var trackingDrag: Boolean = false
    private var downX: Float = 0f
    private var downRawY: Float = 0f
    private var prevRawY: Float = 0f
    private var prevEventTimeMs: Long = 0L
    private var velocityYPxPerSec: Float = 0f
    private var startHeightPx: Int = 0
    private var currentDragHeightPx: Int = 0

    var isDraggingDetent: Boolean = false
        private set

    init {
        addView(content)
        addView(
            grabberContainer,
            LayoutParams(
                (72f * density).roundToInt(),
                (28f * density).roundToInt(),
                Gravity.TOP or Gravity.CENTER_HORIZONTAL,
            ),
        )
    }

    fun syncGrabber(visible: Boolean, pillArgb: Int, canCycle: Boolean) {
        if (visible) {
            if (pillArgb != lastGrabberArgb) {
                grabberPillDrawable.setColor(pillArgb)
                lastGrabberArgb = pillArgb
            }
            if (!lastGrabberVisible || canCycle != lastGrabberCanCycle) {
                grabberContainer.isClickable = canCycle
                grabberContainer.contentDescription = if (canCycle) "Sheet height handle" else null
                grabberContainer.importantForAccessibility = if (canCycle) {
                    View.IMPORTANT_FOR_ACCESSIBILITY_YES
                } else {
                    View.IMPORTANT_FOR_ACCESSIBILITY_NO
                }
                lastGrabberCanCycle = canCycle
            }
            if (!lastGrabberVisible) {
                grabberContainer.visibility = View.VISIBLE
                lastGrabberVisible = true
            }
        } else if (lastGrabberVisible) {
            grabberContainer.visibility = View.GONE
            grabberContainer.isClickable = false
            lastGrabberVisible = false
            lastGrabberCanCycle = false
        }
    }

    fun isAnimatingToHeight(targetHeightPx: Int): Boolean = settleAnim.isAnimatingTo(targetHeightPx)

    fun shouldCancelAnimatorForTarget(desiredHeightPx: Int, detentsChanged: Boolean): Boolean =
        settleAnim.shouldCancelForTarget(desiredHeightPx, detentsChanged, isDraggingDetent)

    fun cancelHeightAnimator() {
        val anim = heightAnimator
        heightAnimator = null
        settleAnim.cancel()
        anim?.cancel()
    }

    fun animateToHeightPx(targetHeightPx: Int) {
        cancelHeightAnimator()
        val currentH = (layoutParams?.height?.takeIf { it > 0 } ?: height).coerceAtLeast(1)
        if (!settleAnim.begin(currentH, targetHeightPx, ValueAnimator.areAnimatorsEnabled())) {
            onApplyHeightPx(targetHeightPx)
            return
        }
        val anim = ValueAnimator.ofInt(currentH, targetHeightPx).apply {
            duration = SHEET_DETENT_SETTLE_MS
            interpolator = DecelerateInterpolator()
            addUpdateListener {
                if (heightAnimator === this && settleAnim.isAnimating) {
                    onApplyHeightPx(it.animatedValue as Int)
                }
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    if (heightAnimator === animation) {
                        heightAnimator = null
                        settleAnim.finish()
                    }
                }

                override fun onAnimationCancel(animation: Animator) {
                    if (heightAnimator === animation) {
                        heightAnimator = null
                        settleAnim.cancel()
                    }
                }
            })
        }
        heightAnimator = anim
        anim.start()
    }

    fun animateToSelectedDetent() {
        val state = detentState ?: return
        val stops = resolveStopsPx()
        val target = stops.getOrElse(state.selectedIndex) { return }
        animateToHeightPx(target)
    }

    fun cancelDetentAnimation() {
        cancelHeightAnimator()
        isDraggingDetent = false
        trackingDrag = false
        activePointerId = MotionEvent.INVALID_POINTER_ID
    }

    private fun cancelDragToCurrentDetent() {
        val wasDragging = isDraggingDetent
        isDraggingDetent = false
        trackingDrag = false
        activePointerId = MotionEvent.INVALID_POINTER_ID
        if (wasDragging) {
            animateToSelectedDetent()
        }
    }

    private fun updateDragPosition(rawY: Float, eventTimeMs: Long) {
        val dt = eventTimeMs - prevEventTimeMs
        if (dt > 0L) {
            val instantVel = (rawY - prevRawY) * 1000f / dt.toFloat()
            velocityYPxPerSec = if (velocityYPxPerSec == 0f) {
                instantVel
            } else {
                velocityYPxPerSec * 0.4f + instantVel * 0.6f
            }
        }
        prevRawY = rawY
        prevEventTimeMs = eventTimeMs
        val stops = resolveStopsPx()
        val rawH = startHeightPx + (downRawY - rawY).roundToInt()
        val clamped = clampDragHeightPx(rawH, stops, canDismiss(), availableHeightPx(), density)
        currentDragHeightPx = clamped
        onApplyHeightPx(clamped)
    }

    private fun finishDrag(releaseTimeMs: Long) {
        val state = detentState
        isDraggingDetent = false
        trackingDrag = false
        activePointerId = MotionEvent.INVALID_POINTER_ID
        if (state == null) return
        val stops = resolveStopsPx()
        // A stationary finger sends no moves. Discard the last fling after a pause.
        val recent = releaseTimeMs - prevEventTimeMs < FLING_SAMPLE_MS
        val choice = state.settleDrag(
            currentHeightPx = currentDragHeightPx,
            stopsPx = stops,
            velocityYPxPerSec = if (recent) velocityYPxPerSec else 0f,
            density = density,
            canDismiss = canDismiss(),
        )
        if (choice == -1) {
            onDragDismiss()
        } else {
            animateToHeightPx(stops.getOrElse(choice) { currentDragHeightPx })
        }
    }

    override fun onInterceptTouchEvent(ev: MotionEvent): Boolean {
        if (detentState == null || isBlockedByPredictiveBack() || !canDrag()) {
            if (trackingDrag || isDraggingDetent) cancelDragToCurrentDetent()
            return false
        }
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (ev.y <= topDragBandPx) {
                    activePointerId = ev.getPointerId(0)
                    downX = ev.x
                    downRawY = ev.getRawY(0)
                    prevRawY = downRawY
                    prevEventTimeMs = ev.eventTime
                    velocityYPxPerSec = 0f
                    startHeightPx = (layoutParams?.height?.takeIf { it > 0 } ?: height).coerceAtLeast(1)
                    currentDragHeightPx = startHeightPx
                    trackingDrag = true
                    isDraggingDetent = false
                } else {
                    trackingDrag = false
                    activePointerId = MotionEvent.INVALID_POINTER_ID
                }
                return false
            }
            MotionEvent.ACTION_MOVE -> {
                if (!trackingDrag) return false
                val idx = ev.findPointerIndex(activePointerId)
                if (idx < 0) return false
                val rawY = ev.getRawY(idx)
                val dy = rawY - downRawY
                val dx = ev.getX(idx) - downX
                if (abs(dy) >= touchSlop && abs(dy) > abs(dx)) {
                    cancelHeightAnimator()
                    isDraggingDetent = true
                    parent?.requestDisallowInterceptTouchEvent(true)
                    updateDragPosition(rawY, ev.eventTime)
                    return true
                }
                return false
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                trackingDrag = false
                activePointerId = MotionEvent.INVALID_POINTER_ID
                return false
            }
        }
        return false
    }

    override fun onTouchEvent(ev: MotionEvent): Boolean {
        if (!isDraggingDetent) return super.onTouchEvent(ev)
        when (ev.actionMasked) {
            MotionEvent.ACTION_MOVE -> {
                val idx = ev.findPointerIndex(activePointerId)
                if (idx >= 0) {
                    updateDragPosition(ev.getRawY(idx), ev.eventTime)
                }
                return true
            }
            MotionEvent.ACTION_POINTER_UP -> {
                if (ev.getPointerId(ev.actionIndex) == activePointerId) {
                    finishDrag(ev.eventTime)
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                finishDrag(ev.eventTime)
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                cancelDragToCurrentDetent()
                return true
            }
        }
        return true
    }

    private companion object {
        const val FLING_SAMPLE_MS: Long = 100L
        const val SHEET_DETENT_SETTLE_MS: Long = 180L
    }
}
