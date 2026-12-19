package exact.android

import android.app.Activity
import android.os.Build
import android.view.View
import android.view.ViewGroup
import android.widget.ArrayAdapter
import android.widget.TextView
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import kotlin.math.min

/**
 * Pure per-dialog state machine for bottom-sheet / centered-modal Predictive Back previews,
 * self-contained inside the opt-in dialog host so dialog-only APKs never link route-stack code (`P9`).
 */
internal class SheetPredictiveBackState {
    internal enum class Phase {
        IDLE,
        SCRUBBING,
        SETTLING_CANCEL,
        COMMITTING,
    }

    var phase: Phase = Phase.IDLE
        private set
    var progress: Float = 0f
        private set
    var swipeEdge: Int = 0
        private set
    var commitToken: Long = 0L
        private set

    private var cancelStartProgress: Float = 0f
    private var cancelStartMs: Long = 0L
    private var reducedMotion: Boolean = false
    private var swipeActive: Boolean = false
    private var swipeInvalidated: Boolean = false

    val isActive: Boolean
        get() = phase != Phase.IDLE

    fun onStarted(swipeEdge: Int, reducedMotion: Boolean, dismissable: Boolean): Boolean {
        if (phase == Phase.COMMITTING) {
            swipeActive = false
            swipeInvalidated = true
            return false
        }
        if (!dismissable) {
            // A swipe begun while `closedby="none"` must not commit if dismissability turns on
            // mid-gesture before the user releases.
            swipeActive = false
            swipeInvalidated = true
            resetPreviewOnly()
            this.reducedMotion = reducedMotion
            return false
        }
        swipeInvalidated = false
        // Track active gesture even under reduced motion so mid-swipe `closedby` revocations
        // (`any -> none -> any`) still fence the release.
        swipeActive = true
        if (reducedMotion) {
            resetPreviewOnly()
            this.reducedMotion = true
            return false
        }
        this.reducedMotion = false
        this.swipeEdge = swipeEdge
        this.progress = 0f
        this.phase = Phase.SCRUBBING
        return true
    }

    fun onProgressed(progress: Float, swipeEdge: Int): Boolean {
        if (phase != Phase.SCRUBBING) return false
        this.progress = if (progress.isFinite()) progress.coerceIn(0f, 1f) else 0f
        this.swipeEdge = swipeEdge
        return true
    }

    fun onCancelled(nowMs: Long): Boolean {
        swipeActive = false
        swipeInvalidated = false
        if (phase == Phase.COMMITTING) return false
        if (phase != Phase.SCRUBBING) {
            resetPreviewOnly()
            return false
        }
        if (reducedMotion || progress <= 0.001f) {
            resetPreviewOnly()
            return false
        }
        cancelStartProgress = progress
        cancelStartMs = nowMs
        phase = Phase.SETTLING_CANCEL
        return true
    }

    fun stepCancel(nowMs: Long): Boolean {
        if (phase != Phase.SETTLING_CANCEL) return false
        val elapsed = (nowMs - cancelStartMs).coerceAtLeast(0L)
        if (elapsed >= ExactDialogHost.SHEET_CANCEL_SETTLE_MS) {
            resetPreviewOnly()
            return false
        }
        val frac = (elapsed.toFloat() / ExactDialogHost.SHEET_CANCEL_SETTLE_MS.toFloat()).coerceIn(0f, 1f)
        val inv = 1f - frac
        val eased = 1f - inv * inv * inv
        progress = (cancelStartProgress * (1f - eased)).coerceAtLeast(0f)
        return true
    }

    /** Invalidate an active swipe when dismissability is revoked or another dialog stacks above. */
    fun invalidateActiveSwipe() {
        if (phase == Phase.SCRUBBING || swipeActive) {
            swipeInvalidated = true
            swipeActive = false
        }
        resetPreviewOnly()
    }

    fun onInvoked(): Long {
        if (swipeInvalidated || phase == Phase.COMMITTING) {
            swipeActive = false
            swipeInvalidated = false
            if (phase != Phase.COMMITTING) resetPreviewOnly()
            return 0L
        }
        swipeActive = false
        commitToken++
        if (phase != Phase.SCRUBBING) {
            progress = 0f
            cancelStartProgress = 0f
            cancelStartMs = 0L
        }
        phase = Phase.COMMITTING
        return commitToken
    }

    fun onCommitTimeout(token: Long): Boolean {
        if (token <= 0L || token != commitToken || phase != Phase.COMMITTING) return false
        resetPreviewOnly()
        return true
    }

    fun onDismissRefused(token: Long, nowMs: Long): Boolean {
        if (token <= 0L || token != commitToken || phase != Phase.COMMITTING) return false
        if (reducedMotion || progress <= 0.001f) {
            resetPreviewOnly()
            return false
        }
        cancelStartProgress = progress
        cancelStartMs = nowMs
        phase = Phase.SETTLING_CANCEL
        return true
    }

    fun resetImmediate() {
        swipeActive = false
        swipeInvalidated = false
        resetPreviewOnly()
    }

    private fun resetPreviewOnly() {
        phase = Phase.IDLE
        progress = 0f
        cancelStartProgress = 0f
        cancelStartMs = 0L
    }
}

/**
 * Decode an `EXDG` dialog tail from [buf], validating every count against remaining bytes
 * rather than arbitrary hard-coded caps (`P3`). Returns `null` if [buf] does not start with
 * `EXDG`.
 */
internal fun decodeDialogTail(
    buf: ByteBuffer,
    tailMagic: Int,
): Pair<List<ExactDialogHost.DialogSpec>, List<Int>>? {
    if (buf.remaining() < 4) return null
    val pos = buf.position()
    val magic = buf.int
    if (magic != tailMagic) {
        buf.position(pos)
        return null
    }
    check(buf.remaining() >= 4) { "truncated EXDG dialog tail header" }
    val count = buf.int
    check(count >= 0 && count <= buf.remaining() / 13) { "invalid EXDG dialog count $count" }
    val rows = ArrayList<ExactDialogHost.DialogSpec>(count.coerceAtMost(256))
    for (i in 0 until count) {
        check(buf.remaining() >= 13) { "truncated EXDG dialog row header" }
        val node = buf.int
        val generation = buf.int
        val kind = buf.get().toInt() and 0xFF
        val commanded = buf.get().toInt() != 0
        val closedby = buf.get().toInt() and 0xFF
        val open = buf.get().toInt() != 0
        val grabber = buf.get().toInt() and 0xFF
        check(grabber <= GRABBER_HIDDEN) { "invalid EXDG dialog grabber $grabber" }
        val title = readDialogUtf8(buf)
        val detents = readDialogUtf8(buf)
        if (detents.isNotEmpty()) {
            parseSheetDetents(detents)
        }
        val message = readDialogUtf8(buf)
        check(buf.remaining() >= 4) { "truncated EXDG action count" }
        val actCount = buf.int
        check(actCount >= 0 && actCount <= buf.remaining() / 10) {
            "invalid EXDG action count $actCount"
        }
        val actions = ArrayList<ExactDialogHost.AlertActionSpec>(actCount.coerceAtMost(64))
        for (j in 0 until actCount) {
            check(buf.remaining() >= 10) { "truncated EXDG action header" }
            val actNode = buf.int
            val actGen = buf.int
            val style = buf.get().toInt() and 0xFF
            val enabled = buf.get().toInt() != 0
            val actTitle = readDialogUtf8(buf)
            val actTestId = readDialogUtf8(buf)
            actions.add(
                ExactDialogHost.AlertActionSpec(
                    actNode, actGen, style, enabled, actTitle, actTestId,
                ),
            )
        }
        rows.add(
            ExactDialogHost.DialogSpec(
                node = node,
                generation = generation,
                kind = kind,
                commanded = commanded,
                closedby = closedby,
                open = open,
                grabber = grabber,
                title = title,
                detents = detents,
                message = message,
                actions = actions,
            ),
        )
    }
    check(buf.remaining() >= 4) { "truncated EXDG open stack count" }
    val openCount = buf.int
    check(openCount >= 0 && openCount <= buf.remaining() / 4) {
        "invalid EXDG open stack count $openCount"
    }
    val openOrder = ArrayList<Int>(openCount.coerceAtMost(64))
    for (i in 0 until openCount) {
        openOrder.add(buf.int)
    }
    return rows to openOrder
}

private fun readDialogUtf8(buf: ByteBuffer): String {
    check(buf.remaining() >= 4) { "truncated EXDG string length" }
    val len = buf.int
    check(len >= 0 && len <= buf.remaining()) { "invalid EXDG string length $len" }
    if (len == 0) return ""
    val raw = ByteArray(len)
    buf.get(raw)
    return String(raw, StandardCharsets.UTF_8)
}

internal object Api34SheetBackCallback {
    fun create(
        onStarted: (swipeEdge: Int, touchYPx: Float) -> Unit,
        onProgressed: (progress: Float, swipeEdge: Int, touchYPx: Float) -> Unit,
        onCancelled: () -> Unit,
        onInvoked: () -> Unit,
    ): OnBackInvokedCallback {
        if (Build.VERSION.SDK_INT < 34) {
            return OnBackInvokedCallback { onInvoked() }
        }
        return object : OnBackAnimationCallback {
            override fun onBackStarted(backEvent: BackEvent) =
                onStarted(backEvent.swipeEdge, backEvent.touchY)
            override fun onBackProgressed(backEvent: BackEvent) =
                onProgressed(backEvent.progress, backEvent.swipeEdge, backEvent.touchY)
            override fun onBackCancelled() = onCancelled()
            override fun onBackInvoked() = onInvoked()
        }
    }
}

private fun easeSheetProgress(rawProgress: Float): Float {
    val clamped = if (rawProgress.isFinite()) rawProgress.coerceIn(0f, 1f) else 0f
    if (clamped <= 0f) return 0f
    if (clamped >= 1f) return 1f
    val inv = 1f - clamped
    return 1f - inv * inv * inv
}

internal fun computeSheetPredictiveBackFrame(
    rawProgress: Float,
    swipeEdge: Int,
    cardWidthPx: Float,
    cardHeightPx: Float,
    density: Float,
    centered: Boolean,
    baseDim: Float,
): ExactDialogHost.Companion.SheetFrame {
    val eased = easeSheetProgress(rawProgress)
    val w = cardWidthPx.coerceAtLeast(1f)
    val h = cardHeightPx.coerceAtLeast(1f)
    val dim = (baseDim * (1f - 0.35f * eased)).coerceIn(0f, 1f)
    return if (centered) {
        val edgeSign = if (swipeEdge == 1) -1f else 1f
        ExactDialogHost.Companion.SheetFrame(
            scaleX = 1f - 0.08f * eased,
            scaleY = 1f - 0.08f * eased,
            txPx = edgeSign * min(12f * density, w * 0.04f) * eased,
            tyPx = 0f,
            pivotXPx = w * 0.5f,
            pivotYPx = h * 0.5f,
            dimAmount = dim,
        )
    } else {
        ExactDialogHost.Companion.SheetFrame(
            scaleX = 1f - 0.04f * eased,
            scaleY = 1f - 0.08f * eased,
            txPx = 0f,
            tyPx = min(48f * density, h * 0.12f) * eased,
            pivotXPx = w * 0.5f,
            pivotYPx = h,
            dimAmount = dim,
        )
    }
}

internal class AlertActionAdapter(
    activity: Activity,
    private val packageName: String,
    private val onChoose: (ExactDialogHost.AlertActionSpec) -> Unit,
) : ArrayAdapter<ExactDialogHost.AlertActionSpec>(activity, android.R.layout.simple_list_item_1, ArrayList()) {
    private var current: List<ExactDialogHost.AlertActionSpec> = emptyList()
    private var defaultTextColors: android.content.res.ColorStateList? = null

    fun replaceAll(actions: List<ExactDialogHost.AlertActionSpec>) {
        current = actions
        clear()
        addAll(actions)
        notifyDataSetChanged()
    }

    override fun areAllItemsEnabled(): Boolean = false

    override fun isEnabled(position: Int): Boolean = current.getOrNull(position)?.enabled == true

    override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
        val view = super.getView(position, convertView, parent) as TextView
        if (defaultTextColors == null) {
            defaultTextColors = view.textColors
        }
        val act = current.getOrNull(position)
        if (act != null) {
            view.text = act.title
            view.isEnabled = act.enabled
            view.alpha = if (act.enabled) 1f else 0.38f
            if (act.style == 2) {
                view.setTextColor(ExactDialogHost.destructiveButtonColorStateList())
            } else {
                defaultTextColors?.let { view.setTextColor(it) }
            }
            if (act.testId.isNotEmpty()) {
                val tid = act.testId
                view.accessibilityDelegate = object : View.AccessibilityDelegate() {
                    override fun onInitializeAccessibilityNodeInfo(
                        host: View,
                        info: android.view.accessibility.AccessibilityNodeInfo,
                    ) {
                        super.onInitializeAccessibilityNodeInfo(host, info)
                        info.viewIdResourceName = "$packageName:id/$tid"
                    }
                }
            } else {
                view.accessibilityDelegate = null
            }
            view.setOnClickListener {
                if (act.enabled) onChoose(act)
            }
        }
        return view
    }
}
