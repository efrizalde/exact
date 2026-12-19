package exact.android

import android.content.Context
import android.graphics.Rect
import android.view.View
import android.widget.FrameLayout

/**
 * Zero-cost playback controls stub compiled into video APKs whose plan never requests
 * `controls` (`LLP 1042`, `P9`).
 */
internal class ExactVideoControls(
    @Suppress("UNUSED_PARAMETER") context: Context,
    @Suppress("UNUSED_PARAMETER") rootLayout: FrameLayout,
    @Suppress("UNUSED_PARAMETER") scene: SceneState,
    @Suppress("UNUSED_PARAMETER") nodeId: Int,
    @Suppress("UNUSED_PARAMETER") canvasView: ExactCanvasView,
    @Suppress("UNUSED_PARAMETER") onTogglePlayPause: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onSeekTo: (Int) -> Unit,
    @Suppress("UNUSED_PARAMETER") onToggleMute: () -> Unit,
    @Suppress("UNUSED_PARAMETER") readPlaying: () -> Boolean?,
    @Suppress("UNUSED_PARAMETER") readMuted: () -> Boolean,
    @Suppress("UNUSED_PARAMETER") readCompleted: () -> Boolean,
    @Suppress("UNUSED_PARAMETER") readPositionMs: () -> Int,
    @Suppress("UNUSED_PARAMETER") readDurationMs: () -> Int,
) : VideoTouch {
    override fun hitsBar(fromBottomDp: Float) = false
    override fun tap() {}
    @Suppress("UNUSED_PARAMETER")
    fun syncGeometry(video: View, clip: Rect?) {}
    fun syncState() {}
    fun setInteractive(@Suppress("UNUSED_PARAMETER") interactive: Boolean) {}
    fun onPlaybackCompleted() {}
    fun onLifecyclePause() {}
    fun onLifecycleResume() {}
    fun detach() {}

    internal companion object {
        const val ENABLED: Boolean = false
    }
}
