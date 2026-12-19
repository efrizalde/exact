package exact.android

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Canvas
import android.graphics.ColorFilter
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.SeekBar
import android.widget.TextView
import kotlin.math.roundToInt

/**
 * Pure deterministic playback controls state machine shared between the Android view overlay
 * and hostless JVM unit tests (`LLP 1042`, `P9`, `P12`).
 */
internal class VideoControlsController {
    internal data class TransportSnapshot(
        // An unavailable player cannot answer isPlaying until preparation finishes.
        val playing: Boolean?,
        val muted: Boolean,
        val completed: Boolean,
        val positionMs: Int,
        val durationMs: Int,
    )

    var barVisible: Boolean = true
        private set
    var scrubbing: Boolean = false
        private set
    var scrubPositionMs: Int = 0
        private set
    var playbackAvailable: Boolean = false
        private set
    var playing: Boolean = false
        private set
    var muted: Boolean = false
        private set
    var completed: Boolean = false
        private set
    var positionMs: Int = 0
        private set
    var durationMs: Int = 0
        private set
    var autoHideArmed: Boolean = false
        private set
    var autoHideDeadlineMs: Long = 0L
        private set
    var detached: Boolean = false
        private set
    var interactive: Boolean = true
        private set

    fun displayPositionMs(): Int = if (scrubbing) scrubPositionMs else positionMs

    fun displayProgress(): Int = positionToProgress(displayPositionMs(), durationMs, SCRUB_MAX)

    fun displayReadout(): String = formatReadout(displayPositionMs(), durationMs)

    fun shouldPoll(): Boolean = !detached && playing && barVisible && !scrubbing

    fun shouldAutoHide(): Boolean = !detached && interactive && playing && barVisible && !scrubbing && !completed

    fun setInteractive(enabled: Boolean, nowMs: Long) {
        if (detached || interactive == enabled) return
        interactive = enabled
        if (!enabled) {
            scrubbing = false
            autoHideArmed = false
            autoHideDeadlineMs = 0L
        } else {
            armOrDisarmAutoHide(nowMs)
        }
    }

    private fun armOrDisarmAutoHide(nowMs: Long) {
        if (shouldAutoHide()) {
            autoHideArmed = true
            autoHideDeadlineMs = nowMs + AUTO_HIDE_MS
        } else {
            autoHideArmed = false
            autoHideDeadlineMs = 0L
        }
    }

    private fun applySnapshot(snapshot: TransportSnapshot) {
        playbackAvailable = snapshot.playing != null
        playing = snapshot.playing == true
        muted = snapshot.muted
        completed = snapshot.completed
        durationMs = snapshot.durationMs.coerceAtLeast(0)
        if (durationMs <= 0) {
            scrubbing = false
        }
        if (!scrubbing) {
            positionMs = if (completed && durationMs > 0) {
                durationMs
            } else {
                clampPosition(snapshot.positionMs, durationMs)
            }
        }
    }

    fun syncFromPlayer(snapshot: TransportSnapshot, nowMs: Long) {
        if (detached) return
        val wasPlaying = playing
        applySnapshot(snapshot)
        if (completed) {
            barVisible = true
            autoHideArmed = false
            autoHideDeadlineMs = 0L
        } else if (!playing) {
            autoHideArmed = false
            autoHideDeadlineMs = 0L
        } else if (!wasPlaying && barVisible && !autoHideArmed) {
            armOrDisarmAutoHide(nowMs)
        }
    }

    fun onTapVideo(nowMs: Long) {
        if (detached || !interactive) return
        if (barVisible) {
            if (!scrubbing) {
                barVisible = false
                autoHideArmed = false
                autoHideDeadlineMs = 0L
            }
        } else {
            barVisible = true
            armOrDisarmAutoHide(nowMs)
        }
    }

    fun onTapBar(nowMs: Long) {
        if (detached || !interactive) return
        barVisible = true
        armOrDisarmAutoHide(nowMs)
    }

    fun onTogglePlayPause(
        nowMs: Long,
        toggleAction: () -> Unit,
        readState: () -> TransportSnapshot,
    ) {
        if (detached || !interactive || !playbackAvailable) return
        toggleAction()
        applySnapshot(readState())
        barVisible = true
        armOrDisarmAutoHide(nowMs)
    }

    fun onToggleMute(
        nowMs: Long,
        toggleAction: () -> Unit,
        readState: () -> TransportSnapshot,
    ) {
        if (detached || !interactive) return
        toggleAction()
        applySnapshot(readState())
        barVisible = true
        armOrDisarmAutoHide(nowMs)
    }

    fun onScrubStart() {
        if (detached || !interactive || durationMs <= 0) return
        scrubbing = true
        scrubPositionMs = positionMs
        barVisible = true
        autoHideArmed = false
        autoHideDeadlineMs = 0L
    }

    fun onScrubProgress(progress: Int) {
        if (detached || !scrubbing) return
        scrubPositionMs = progressToPositionMs(progress, durationMs, SCRUB_MAX)
    }

    fun onScrubCancel(nowMs: Long) {
        if (detached || !scrubbing) return
        scrubbing = false
        armOrDisarmAutoHide(nowMs)
    }

    fun onScrubEnd(
        progress: Int,
        nowMs: Long,
        seekAction: (Int) -> Unit,
        readState: () -> TransportSnapshot,
    ) {
        if (detached || !interactive || !scrubbing) {
            scrubbing = false
            return
        }
        val targetMs = if (durationMs > 0) progressToPositionMs(progress, durationMs, SCRUB_MAX) else 0
        scrubbing = false
        scrubPositionMs = targetMs
        if (durationMs > 0) {
            seekAction(targetMs)
        }
        val snap = readState()
        applySnapshot(snap)
        positionMs = if (durationMs > 0) clampPosition(targetMs, durationMs) else 0
        barVisible = true
        armOrDisarmAutoHide(nowMs)
    }

    fun onPlaybackCompleted() {
        if (detached) return
        playing = false
        completed = true
        if (durationMs > 0 && !scrubbing) {
            positionMs = durationMs
        }
        barVisible = true
        autoHideArmed = false
        autoHideDeadlineMs = 0L
    }

    fun onTimerTick(nowMs: Long): Boolean {
        if (detached || !autoHideArmed) return false
        if (nowMs >= autoHideDeadlineMs && shouldAutoHide()) {
            barVisible = false
            autoHideArmed = false
            autoHideDeadlineMs = 0L
            return true
        }
        return false
    }

    fun onLifecyclePause() {
        if (detached) return
        scrubbing = false
        autoHideArmed = false
        autoHideDeadlineMs = 0L
    }

    fun onLifecycleResume(snapshot: TransportSnapshot, nowMs: Long) {
        if (detached) return
        syncFromPlayer(snapshot, nowMs)
        if (barVisible && shouldAutoHide()) {
            armOrDisarmAutoHide(nowMs)
        }
    }

    fun detach() {
        detached = true
        scrubbing = false
        autoHideArmed = false
        autoHideDeadlineMs = 0L
    }

    internal companion object {
        const val AUTO_HIDE_MS: Long = 3000L
        const val POLL_INTERVAL_MS: Long = 250L
        const val SCRUB_MAX: Int = 1000

        fun clampPosition(positionMs: Int, durationMs: Int): Int {
            val nonNeg = positionMs.coerceAtLeast(0)
            return if (durationMs > 0) nonNeg.coerceAtMost(durationMs) else nonNeg
        }

        fun positionToProgress(positionMs: Int, durationMs: Int, max: Int = SCRUB_MAX): Int {
            if (durationMs <= 0 || max <= 0) return 0
            val clamped = positionMs.coerceIn(0, durationMs)
            return ((clamped.toLong() * max.toLong() + durationMs / 2L) / durationMs.toLong())
                .toInt()
                .coerceIn(0, max)
        }

        fun progressToPositionMs(progress: Int, durationMs: Int, max: Int = SCRUB_MAX): Int {
            if (durationMs <= 0 || max <= 0) return 0
            val clamped = progress.coerceIn(0, max)
            return ((clamped.toLong() * durationMs.toLong() + max / 2L) / max.toLong())
                .toInt()
                .coerceIn(0, durationMs)
        }

        fun formatTime(ms: Int): String {
            val totalSeconds = (ms.coerceAtLeast(0) / 1000)
            val hours = totalSeconds / 3600
            val minutes = (totalSeconds % 3600) / 60
            val seconds = totalSeconds % 60
            return if (hours > 0) {
                val mStr = if (minutes < 10) "0$minutes" else "$minutes"
                val sStr = if (seconds < 10) "0$seconds" else "$seconds"
                "$hours:$mStr:$sStr"
            } else {
                val sStr = if (seconds < 10) "0$seconds" else "$seconds"
                "$minutes:$sStr"
            }
        }

        fun formatReadout(positionMs: Int, durationMs: Int): String =
            if (durationMs > 0) {
                "${formatTime(positionMs)} / ${formatTime(durationMs)}"
            } else {
                formatTime(positionMs)
            }
    }
}

/** The canvas paints authored content over the video and its controls in one pass. */
internal class ExactVideoControls(
    context: Context,
    private val rootLayout: FrameLayout,
    private val scene: SceneState,
    private val nodeId: Int,
    private val canvasView: ExactCanvasView,
    private val onTogglePlayPause: () -> Unit,
    private val onSeekTo: (Int) -> Unit,
    private val onToggleMute: () -> Unit,
    private val readPlaying: () -> Boolean?,
    private val readMuted: () -> Boolean,
    private val readCompleted: () -> Boolean,
    private val readPositionMs: () -> Int,
    private val readDurationMs: () -> Int,
) : VideoTouch {
    private val density = context.resources.displayMetrics.density
    private val handler = Handler(Looper.getMainLooper())
    private val controller = VideoControlsController()
    private val iconSizePx = dp(22f)
    private val playPauseIcon = PlayPauseIconDrawable(iconSizePx)
    private val muteIcon = MuteIconDrawable(iconSizePx)

    private val overlay: ControlsOverlayView
    private val scrimView: View
    private val barView: LinearLayout
    private val playPauseButton: ImageButton
    private val timeView: TextView
    private val seekBar: SeekBar
    private val muteButton: ImageButton

    override val accessibilityView: View? get() = overlay.takeIf { accessible }
    private var accessible = false
    private var lifecyclePaused = false
    private var clipRect: Rect? = null
    private val barHeightPx = dp(44f)

    private val pollRunnable = object : Runnable {
        override fun run() {
            if (controller.detached || lifecyclePaused) return
            controller.syncFromPlayer(readSnapshot(), SystemClock.uptimeMillis())
            applyUi()
            scheduleTimers()
        }
    }

    private val autoHideRunnable = Runnable {
        if (controller.detached || lifecyclePaused) return@Runnable
        if (controller.onTimerTick(SystemClock.uptimeMillis())) {
            applyUi()
            scheduleTimers()
        }
    }

    init {
        val scrimHeightPx = dp(60f)
        val buttonSizePx = dp(36f)
        val padH = dp(6f)
        val padV = dp(4f)
        val white = 0xFFFFFFFF.toInt()
        val trackColor = 0x55FFFFFF

        overlay = ControlsOverlayView(context).apply {
            clipChildren = true
            clipToPadding = true
            setOnClickListener { tap() }
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
        }

        scrimView = View(context).apply {
            background = GradientDrawable(
                GradientDrawable.Orientation.BOTTOM_TOP,
                intArrayOf(0xCC000000.toInt(), 0x00000000),
            )
            isClickable = false
            isFocusable = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        overlay.addView(
            scrimView,
            FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, scrimHeightPx, Gravity.BOTTOM),
        )

        barView = LinearLayout(context).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(padH, padV, padH, padV)
            isClickable = true
            isFocusable = false
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            setOnClickListener {
                controller.onTapBar(SystemClock.uptimeMillis())
                applyUi()
                scheduleTimers()
            }
        }

        playPauseButton = ImageButton(context).apply {
            background = null
            scaleType = ImageView.ScaleType.FIT_CENTER
            setPadding(dp(7f), dp(7f), dp(7f), dp(7f))
            setImageDrawable(playPauseIcon)
            contentDescription = "Play"
            setOnClickListener {
                controller.onTogglePlayPause(
                    nowMs = SystemClock.uptimeMillis(),
                    toggleAction = onTogglePlayPause,
                    readState = ::readSnapshot,
                )
                applyUi()
                scheduleTimers()
            }
        }
        barView.addView(playPauseButton, LinearLayout.LayoutParams(buttonSizePx, buttonSizePx))

        timeView = TextView(context).apply {
            setTextColor(white)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            fontFeatureSettings = "tnum"
            setSingleLine(true)
            setPadding(dp(4f), 0, dp(6f), 0)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            text = VideoControlsController.formatReadout(0, 0)
        }
        barView.addView(
            timeView,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT,
            ),
        )

        seekBar = SeekBar(context).apply {
            max = VideoControlsController.SCRUB_MAX
            progressTintList = ColorStateList.valueOf(white)
            thumbTintList = ColorStateList.valueOf(white)
            progressBackgroundTintList = ColorStateList.valueOf(trackColor)
            splitTrack = false
            contentDescription = "Seek video"
            // AbsSeekBar calls onStopTrackingTouch while handling a cancellation.
            setOnTouchListener { _, event ->
                if (event.actionMasked == MotionEvent.ACTION_CANCEL) cancelActiveScrub()
                false
            }
            setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                private var trackingTouch = false

                override fun onProgressChanged(sb: SeekBar?, progress: Int, fromUser: Boolean) {
                    if (!fromUser || controller.detached || lifecyclePaused) return
                    if (trackingTouch) {
                        controller.onScrubProgress(progress)
                        timeView.text = controller.displayReadout()
                    } else {
                        // Keys and accessibility actions change progress without a drag.
                        controller.onScrubStart()
                        commit(progress)
                    }
                }

                override fun onStartTrackingTouch(sb: SeekBar?) {
                    trackingTouch = true
                    if (controller.detached || lifecyclePaused) return
                    controller.onScrubStart()
                    applyUi()
                    scheduleTimers()
                }

                override fun onStopTrackingTouch(sb: SeekBar?) {
                    trackingTouch = false
                    if (!controller.scrubbing) return
                    commit(sb?.progress ?: 0)
                }

                private fun commit(progress: Int) {
                    controller.onScrubEnd(
                        progress = progress,
                        nowMs = SystemClock.uptimeMillis(),
                        seekAction = onSeekTo,
                        readState = ::readSnapshot,
                    )
                    applyUi()
                    scheduleTimers()
                }
            })
        }
        barView.addView(
            seekBar,
            LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f),
        )

        muteButton = ImageButton(context).apply {
            background = null
            scaleType = ImageView.ScaleType.FIT_CENTER
            setPadding(dp(7f), dp(7f), dp(7f), dp(7f))
            setImageDrawable(muteIcon)
            contentDescription = "Mute"
            setOnClickListener {
                controller.onToggleMute(
                    nowMs = SystemClock.uptimeMillis(),
                    toggleAction = onToggleMute,
                    readState = ::readSnapshot,
                )
                applyUi()
                scheduleTimers()
            }
        }
        barView.addView(muteButton, LinearLayout.LayoutParams(buttonSizePx, buttonSizePx))

        overlay.addView(
            barView,
            FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, barHeightPx, Gravity.BOTTOM),
        )

        rootLayout.addView(overlay, FrameLayout.LayoutParams(1, 1))
        syncState()
    }

    private fun dp(value: Float): Int = (value * density).roundToInt().coerceAtLeast(1)

    private fun readSnapshot(): VideoControlsController.TransportSnapshot =
        VideoControlsController.TransportSnapshot(
            playing = readPlaying(),
            muted = readMuted(),
            completed = readCompleted(),
            positionMs = readPositionMs(),
            durationMs = readDurationMs(),
        )

    override fun hitsBar(fromBottomDp: Float): Boolean =
        controller.barVisible && fromBottomDp * density <= barHeightPx

    fun syncGeometry(video: View, clip: Rect?) {
        val params = video.layoutParams
        if (overlay.layoutParams !== params) {
            overlay.layoutParams = params
            timeView.visibility = if (params.width < dp(180f)) View.GONE else View.VISIBLE
        }
        if (clip != clipRect) {
            clipRect = clip
            overlay.clipBounds = clip
        }
        if (overlay.outlineProvider !== video.outlineProvider) {
            overlay.outlineProvider = video.outlineProvider
            overlay.clipToOutline = video.clipToOutline
        }
        overlay.alpha = video.alpha
        overlay.scaleX = video.scaleX
        overlay.scaleY = video.scaleY
        overlay.rotation = video.rotation
        overlay.z = stackZ(video.z)
    }

    fun syncState() {
        if (controller.detached) return
        controller.syncFromPlayer(readSnapshot(), SystemClock.uptimeMillis())
        applyUi()
        scheduleTimers()
    }

    fun setInteractive(interactive: Boolean) {
        if (controller.detached) return
        val expose = exposesControls(scene, nodeId, interactive)
        if (controller.interactive == interactive && accessible == expose) return
        if (!interactive) overlay.cancelTouch()
        accessible = expose
        controller.setInteractive(interactive, SystemClock.uptimeMillis())
        applyUi()
        scheduleTimers()
    }

    fun onPlaybackCompleted() {
        if (controller.detached) return
        controller.onPlaybackCompleted()
        applyUi()
        scheduleTimers()
    }

    fun onLifecyclePause() {
        lifecyclePaused = true
        overlay.cancelTouch()
        handler.removeCallbacks(pollRunnable)
        handler.removeCallbacks(autoHideRunnable)
        controller.onLifecyclePause()
    }

    fun onLifecycleResume() {
        lifecyclePaused = false
        if (controller.detached) return
        controller.onLifecycleResume(readSnapshot(), SystemClock.uptimeMillis())
        applyUi()
        scheduleTimers()
    }

    fun detach() {
        if (controller.detached) return
        controller.detach()
        overlay.cancelTouch()
        handler.removeCallbacks(pollRunnable)
        handler.removeCallbacks(autoHideRunnable)
        rootLayout.removeView(overlay)
    }

    override fun tap() {
        if (controller.detached || lifecyclePaused || !controller.interactive) return
        if (!controller.barVisible) controller.syncFromPlayer(readSnapshot(), SystemClock.uptimeMillis())
        controller.onTapVideo(SystemClock.uptimeMillis())
        applyUi()
        scheduleTimers()
    }

    private fun cancelActiveScrub() {
        if (controller.detached || !controller.scrubbing) return
        val now = SystemClock.uptimeMillis()
        controller.onScrubCancel(now)
        controller.syncFromPlayer(readSnapshot(), now)
        applyUi()
        scheduleTimers()
    }

    private fun applyUi() {
        val showBar = controller.barVisible
        val barVis = if (showBar) View.VISIBLE else View.GONE
        if (barView.visibility != barVis) barView.visibility = barVis
        if (scrimView.visibility != barVis) scrimView.visibility = barVis
        val interactive = controller.interactive
        val axMode = if (accessible) {
            View.IMPORTANT_FOR_ACCESSIBILITY_YES
        } else {
            View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        if (overlay.importantForAccessibility != axMode) {
            overlay.importantForAccessibility = axMode
        }
        if (overlay.isClickable != interactive) overlay.isClickable = interactive
        if (barView.isClickable != interactive) barView.isClickable = interactive
        val canPlay = interactive && controller.playbackAvailable
        if (playPauseButton.isEnabled != canPlay) playPauseButton.isEnabled = canPlay
        if (muteButton.isEnabled != interactive) muteButton.isEnabled = interactive
        overlay.contentDescription = if (accessible) {
            if (showBar) "Hide video controls" else "Show video controls"
        } else {
            null
        }

        val playing = controller.playing
        if (playPauseIcon.playing != playing) {
            playPauseIcon.playing = playing
            playPauseIcon.invalidateSelf()
        }
        playPauseButton.contentDescription = if (playing) "Pause" else "Play"

        val muted = controller.muted
        if (muteIcon.muted != muted) {
            muteIcon.muted = muted
            muteIcon.invalidateSelf()
        }
        muteButton.contentDescription = if (muted) "Unmute" else "Mute"

        val seekable = interactive && controller.durationMs > 0
        if (seekBar.isEnabled != seekable) {
            if (!seekable) overlay.cancelTouch()
            seekBar.isEnabled = seekable
        }
        if (!controller.scrubbing) {
            val targetProgress = controller.displayProgress()
            if (seekBar.progress != targetProgress) {
                seekBar.progress = targetProgress
            }
        }
        val readout = controller.displayReadout()
        if (timeView.text != readout) {
            timeView.text = readout
        }
    }

    private fun scheduleTimers() {
        handler.removeCallbacks(pollRunnable)
        handler.removeCallbacks(autoHideRunnable)
        if (controller.detached || lifecyclePaused) return
        if (controller.shouldPoll()) {
            handler.postDelayed(pollRunnable, VideoControlsController.POLL_INTERVAL_MS)
        }
        if (controller.autoHideArmed) {
            val delay = (controller.autoHideDeadlineMs - SystemClock.uptimeMillis()).coerceAtLeast(0L)
            handler.postDelayed(autoHideRunnable, delay)
        }
    }

    private inner class ControlsOverlayView(context: Context) : FrameLayout(context), VideoControlsOverlay {
        private var downTime = -1L

        override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(info)
            if (accessible) info.setParent(canvasView, nodeId)
        }

        fun cancelTouch() {
            if (downTime < 0L) return
            // Cancel through the same child that received DOWN, while it is still enabled.
            val cancel = MotionEvent.obtain(downTime, SystemClock.uptimeMillis(), MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
            try {
                dispatchTouchEvent(cancel)
            } finally {
                cancel.recycle()
            }
        }

        override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
            when (ev.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    if (!controller.interactive || !controller.barVisible || ev.y < height - barHeightPx) return false
                    if (clipRect?.contains(ev.x.toInt(), ev.y.toInt()) == false) return false
                    downTime = ev.downTime
                }
                MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_UP -> downTime = -1L
            }
            return super.dispatchTouchEvent(ev)
        }
    }

    private class PlayPauseIconDrawable(private val sizePx: Int) : Drawable() {
        var playing: Boolean = false
        private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFFFFFFF.toInt()
            style = Paint.Style.FILL
        }
        private val path = Path()

        override fun getIntrinsicWidth(): Int = sizePx
        override fun getIntrinsicHeight(): Int = sizePx

        override fun draw(canvas: Canvas) {
            val b = bounds
            val w = b.width().toFloat()
            val h = b.height().toFloat()
            if (w <= 0f || h <= 0f) return
            val l = b.left.toFloat()
            val t = b.top.toFloat()
            if (playing) {
                val r = w * 0.08f
                canvas.drawRoundRect(l + w * 0.22f, t + h * 0.16f, l + w * 0.42f, t + h * 0.84f, r, r, paint)
                canvas.drawRoundRect(l + w * 0.58f, t + h * 0.16f, l + w * 0.78f, t + h * 0.84f, r, r, paint)
            } else {
                path.reset()
                path.moveTo(l + w * 0.26f, t + h * 0.16f)
                path.lineTo(l + w * 0.84f, t + h * 0.50f)
                path.lineTo(l + w * 0.26f, t + h * 0.84f)
                path.close()
                canvas.drawPath(path, paint)
            }
        }

        override fun setAlpha(alpha: Int) {
            paint.alpha = alpha
        }

        override fun setColorFilter(colorFilter: ColorFilter?) {
            paint.colorFilter = colorFilter
        }

        @Deprecated("Deprecated in Android framework")
        @Suppress("OVERRIDE_DEPRECATION")
        override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
    }

    private class MuteIconDrawable(private val sizePx: Int) : Drawable() {
        var muted: Boolean = false
        private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFFFFFFF.toInt()
            style = Paint.Style.FILL
        }
        private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFFFFFFF.toInt()
            style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
        }
        private val path = Path()

        override fun getIntrinsicWidth(): Int = sizePx
        override fun getIntrinsicHeight(): Int = sizePx

        override fun draw(canvas: Canvas) {
            val b = bounds
            val w = b.width().toFloat()
            val h = b.height().toFloat()
            if (w <= 0f || h <= 0f) return
            val l = b.left.toFloat()
            val t = b.top.toFloat()
            strokePaint.strokeWidth = (w * 0.09f).coerceAtLeast(1.5f)
            path.reset()
            path.moveTo(l + w * 0.14f, t + h * 0.38f)
            path.lineTo(l + w * 0.34f, t + h * 0.38f)
            path.lineTo(l + w * 0.56f, t + h * 0.20f)
            path.lineTo(l + w * 0.56f, t + h * 0.80f)
            path.lineTo(l + w * 0.34f, t + h * 0.62f)
            path.lineTo(l + w * 0.14f, t + h * 0.62f)
            path.close()
            canvas.drawPath(path, fillPaint)
            if (muted) {
                canvas.drawLine(l + w * 0.66f, t + h * 0.34f, l + w * 0.88f, t + h * 0.66f, strokePaint)
                canvas.drawLine(l + w * 0.88f, t + h * 0.34f, l + w * 0.66f, t + h * 0.66f, strokePaint)
            } else {
                canvas.drawArc(
                    l + w * 0.48f,
                    t + h * 0.30f,
                    l + w * 0.78f,
                    t + h * 0.70f,
                    -45f,
                    90f,
                    false,
                    strokePaint,
                )
                canvas.drawArc(
                    l + w * 0.52f,
                    t + h * 0.18f,
                    l + w * 0.90f,
                    t + h * 0.82f,
                    -50f,
                    100f,
                    false,
                    strokePaint,
                )
            }
        }

        override fun setAlpha(alpha: Int) {
            fillPaint.alpha = alpha
            strokePaint.alpha = alpha
        }

        override fun setColorFilter(colorFilter: ColorFilter?) {
            fillPaint.colorFilter = colorFilter
            strokePaint.colorFilter = colorFilter
        }

        @Deprecated("Deprecated in Android framework")
        @Suppress("OVERRIDE_DEPRECATION")
        override fun getOpacity(): Int = PixelFormat.TRANSLUCENT
    }

    internal companion object {
        const val ENABLED: Boolean = true

        // Underlays occupy consecutive negative integers. The canvas is at zero.
        fun stackZ(videoZ: Float): Float = videoZ + 0.5f

        fun exposesControls(scene: SceneState, nodeId: Int, interactive: Boolean): Boolean =
            interactive && !scene.isEffectivelyAxHidden(nodeId)
    }
}
