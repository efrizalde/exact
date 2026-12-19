package exact.android

import android.content.Context
import android.graphics.Canvas
import android.widget.FrameLayout
import java.nio.ByteBuffer

internal const val EXACT_VIDEO_CONTROLS_ENABLED = false

/**
 * Zero-cost video host stub compiled into Android APKs that declare no `<video>` nodes (`P9`).
 */
internal class ExactVideoHost(
    @Suppress("UNUSED_PARAMETER") context: Context,
    @Suppress("UNUSED_PARAMETER") rootLayout: FrameLayout,
    @Suppress("UNUSED_PARAMETER") scene: SceneState,
    @Suppress("UNUSED_PARAMETER") canvasView: ExactCanvasView,
    @Suppress("UNUSED_PARAMETER") address: (String) -> String,
) {
    val enabled: Boolean = false
    fun clear() {}
    fun resetAll() {}
    fun applyTail(@Suppress("UNUSED_PARAMETER") buf: ByteBuffer) {}
    fun isVideoAncestor(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false
    fun isAnyVideoSpecAncestor(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false
    fun hasLiveVideoSpec(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false
    fun isVideoVisible(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false
    fun punchVideoDescendants(
        @Suppress("UNUSED_PARAMETER") canvas: Canvas,
        @Suppress("UNUSED_PARAMETER") container: SceneNode,
        @Suppress("UNUSED_PARAMETER") wPx: Float,
        @Suppress("UNUSED_PARAMETER") hPx: Float,
        @Suppress("UNUSED_PARAMETER") density: Float,
        @Suppress("UNUSED_PARAMETER") viewHeightPx: Float,
        @Suppress("UNUSED_PARAMETER") hiddenReorderRowId: Int,
        @Suppress("UNUSED_PARAMETER") transformFor: (Int) -> GestureController.TransformState?,
        @Suppress("UNUSED_PARAMETER") punchLeaf: (Canvas, SceneNode, Float, Float) -> Unit,
    ) {}
    fun sync() {}
    fun onPause() {}
    fun onResume() {}
    fun onDestroy() {}
}
