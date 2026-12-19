package exact.android

import android.widget.FrameLayout
import exact.android.images.ImageStore
import java.nio.ByteBuffer

/**
 * Zero-cost dialog host stub compiled into Android APKs that declare no `<dialog>` / alertdialog
 * nodes (`P9`). Replaced by `dialogs/ExactDialogHost.kt` when `--has-dialogs` is `1`.
 */
internal class ExactDialogHost(
    @Suppress("UNUSED_PARAMETER") activity: ExactActivity,
    @Suppress("UNUSED_PARAMETER") scene: SceneState,
    @Suppress("UNUSED_PARAMETER") measurer: TextMeasurer,
    @Suppress("UNUSED_PARAMETER") images: ImageStore,
    @Suppress("UNUSED_PARAMETER") vectors: ExactVectorRenderer,
    @Suppress("UNUSED_PARAMETER") themeState: ExactThemeState,
    @Suppress("UNUSED_PARAMETER") owner: OwnerGate,
    @Suppress("UNUSED_PARAMETER") handleProvider: () -> Long,
    @Suppress("UNUSED_PARAMETER") nowMsProvider: () -> Long,
    @Suppress("UNUSED_PARAMETER") onDrainOwner: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onPress: (Long, Int, Int) -> Unit,
    @Suppress("UNUSED_PARAMETER") onScrollReport: (ExactCanvasView, Int, Float) -> Unit,
    @Suppress("UNUSED_PARAMETER") onGestureCommit: (ExactCanvasView, Long, Int, Int, Int, String) -> Unit,
    @Suppress("UNUSED_PARAMETER") onCreateSheetFieldHost: (FrameLayout, ExactCanvasView?, () -> Boolean) -> ExactFieldHost,
    @Suppress("UNUSED_PARAMETER") onCreateSheetNativeViewHost: ((FrameLayout, ExactCanvasView) -> NativeViewHostSlot?)? = null,
    @Suppress("UNUSED_PARAMETER") onSheetLocalScroll: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onCaptureHostFieldFocus: () -> ExactFieldHost.SavedFieldFocus? = { null },
    @Suppress("UNUSED_PARAMETER") onCaptureHostAxFocus: () -> Long = { 0L },
    @Suppress("UNUSED_PARAMETER") onRestoreHostFocus: (ExactFieldHost.SavedFieldFocus?, Long) -> Unit = { _, _ -> },
    @Suppress("UNUSED_PARAMETER") onDrainOwnerAndSettle: ((() -> Unit) -> Unit)? = null,
    @Suppress("UNUSED_PARAMETER") onSurfaceActivityChanged: () -> Unit = {},
) {
    fun clear() {}
    fun resetNativeViews() {}
    fun isDialogOpen(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false
    fun hasDesiredOpenDialog(): Boolean = false
    fun hasOpenDialog(): Boolean = false
    fun topFields(): ExactFieldHost? = null
    fun topCanvas(): ExactCanvasView? = null
    fun applyTail(@Suppress("UNUSED_PARAMETER") buf: ByteBuffer) {}
    @Suppress("UNUSED_PARAMETER") fun sync(darkMode: Boolean, commands: ByteBuffer?) {}
    fun onSceneUpdated() {}
    fun layoutFrame() {}
    fun sheetCanvasFor(@Suppress("UNUSED_PARAMETER") node: SceneNode): ExactCanvasView? = null
    fun invalidateCanvases() {}
    fun onThemeChanged(@Suppress("UNUSED_PARAMETER") darkMode: Boolean) {}
    fun onPausePredictiveBack() {}
    fun onResumePredictiveBack() {}
    fun cancelPredictiveBackImmediate() {}
    fun onActivityActiveChanged(@Suppress("UNUSED_PARAMETER") active: Boolean) {}
    fun syncAccessibilityTrackingBeforeDelta() {}
    fun onDestroy() {}

    internal companion object {
        const val ENABLED: Boolean = false
    }
}
