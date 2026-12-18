package exact.android

import android.app.Activity
import android.graphics.Rect
import java.lang.reflect.Proxy
import kotlin.math.roundToInt

/**
 * The builder declares the optional Window Extensions library for apps that
 * use fold geometry (LLP 1212.003 D3). Reflection keeps the host independent
 * of the device's library version.
 *
 * Separating folds use Activity coordinates, including half-open book and
 * tabletop postures and flat displays with a physical hinge.
 */
class ExactFoldBridge(
    private val activity: Activity,
    private val onFoldChanged: (FoldGeometry) -> Unit,
) {
    /** Decoded foldable posture geometry emitted from a WindowLayoutInfo update. */
    data class FoldGeometry(
        val dualScreen: Boolean,
        val hingeXDp: Int,
        val hingeWDp: Int,
        val horizontal: Boolean = false,
        val hingeYDp: Int = 0,
        val hingeHDp: Int = 0,
    )

    private var layoutComponent: Any? = null
    private var listenerProxy: Any? = null
    private var removeMethod: java.lang.reflect.Method? = null
    @Volatile
    var latestGeometry: FoldGeometry = FoldGeometry(false, 0, 0)
        private set

    fun start() {
        try {
            val providerCls = Class.forName("androidx.window.extensions.WindowExtensionsProvider")
            val getExt = providerCls.getMethod("getWindowExtensions")
            val extensions = getExt.invoke(null) ?: return
            val getLayout = extensions.javaClass.getMethod("getWindowLayoutComponent")
            val component = getLayout.invoke(extensions) ?: return

            // Prefer Extensions v2+ `androidx.window.extensions.core.util.function.Consumer`
            // (Android 13+), falling back to `java.util.function.Consumer` (Android 12L).
            val consumerCls = try {
                Class.forName("androidx.window.extensions.core.util.function.Consumer")
            } catch (_: ClassNotFoundException) {
                Class.forName("java.util.function.Consumer")
            }
            val addMethod = try {
                component.javaClass.getMethod(
                    "addWindowLayoutInfoListener",
                    android.content.Context::class.java,
                    consumerCls,
                )
            } catch (_: NoSuchMethodException) {
                component.javaClass.getMethod(
                    "addWindowLayoutInfoListener",
                    Activity::class.java,
                    consumerCls,
                )
            }
            val remMethod = component.javaClass.getMethod(
                "removeWindowLayoutInfoListener",
                consumerCls,
            )
            val proxy = Proxy.newProxyInstance(
                consumerCls.classLoader,
                arrayOf(consumerCls),
            ) { _, method, args ->
                if (method.name == "accept" && args != null && args.isNotEmpty()) {
                    handleLayoutInfo(args[0])
                }
                null
            }
            addMethod.invoke(component, activity, proxy)
            layoutComponent = component
            listenerProxy = proxy
            removeMethod = remMethod
        } catch (_: Throwable) {
            // Keep the continuous viewport if the provider is absent or incompatible.
        }
    }

    fun stop() {
        val component = layoutComponent ?: return
        val proxy = listenerProxy ?: return
        val rem = removeMethod ?: return
        layoutComponent = null
        listenerProxy = null
        removeMethod = null
        try {
            rem.invoke(component, proxy)
        } catch (_: Throwable) {
        }
    }

    private fun handleLayoutInfo(info: Any?) {
        if (info == null) return
        try {
            val features = info.javaClass.getMethod("getDisplayFeatures").invoke(info) as? List<*>
                ?: return
            val density = activity.resources.displayMetrics.density.coerceAtLeast(1f)
            val geom = resolveFeatures(features, density)
            latestGeometry = geom
            onFoldChanged(geom)
        } catch (_: Throwable) {
        }
    }

    internal companion object {
        private const val TYPE_FOLD = 1
        private const val TYPE_HINGE = 2
        private const val STATE_FLAT = 1
        private const val STATE_HALF_OPENED = 2

        /**
         * Resolve WindowExtensions display features into [FoldGeometry].
         *
         * Handles:
         * - Vertical physical hinges (`TYPE_HINGE`), half-opened book folds (`STATE_HALF_OPENED`),
         *   and flat separating folds (`TYPE_FOLD` + `STATE_FLAT` with non-zero seam width or
         *   `isSeparating == true`).
         * - Horizontal tabletop folds (`bounds.width() > bounds.height()`): marks `dualScreen = true`
         *   with `horizontal = true`, preserving `(hingeYDp, hingeHDp)` while keeping `(hingeXDp,
         *   hingeWDp) = (0, 0)` so vertical column-split math normalizes safely.
         */
        fun resolveFeatures(features: List<*>, density: Float): FoldGeometry {
            val d = density.coerceAtLeast(1f)
            var fallbackHorizontal: FoldGeometry? = null
            for (feature in features) {
                if (feature == null) continue
                val cls = feature.javaClass
                val bounds = runCatching { cls.getMethod("getBounds").invoke(feature) as? Rect }
                    .getOrNull() ?: continue
                val bw = bounds.width()
                val bh = bounds.height()
                if (bw <= 0 && bh <= 0) continue

                val type = runCatching { cls.getMethod("getType").invoke(feature) as? Int }
                    .getOrNull() ?: 0
                val state = runCatching { cls.getMethod("getState").invoke(feature) as? Int }
                    .getOrNull() ?: 0
                val explicitSeparating = runCatching {
                    cls.getMethod("isSeparating").invoke(feature) as? Boolean
                }.getOrNull()

                val isVertical = bh > bw
                val isHorizontal = bw > bh
                if (!isVertical && !isHorizontal) continue

                val isSeparating = explicitSeparating ?: when {
                    type == TYPE_HINGE -> true
                    state == STATE_HALF_OPENED -> true
                    // Flat fold (`TYPE_FOLD` + `STATE_FLAT`) separates only when it carries a
                    // physical seam thickness across its minor axis (or explicit `isSeparating`).
                    type == TYPE_FOLD && state == STATE_FLAT -> if (isVertical) bw > 0 else bh > 0
                    else -> false
                }
                if (!isSeparating) continue

                if (isVertical) {
                    return FoldGeometry(
                        dualScreen = true,
                        hingeXDp = (bounds.left / d).roundToInt().coerceAtLeast(0),
                        hingeWDp = (bw / d).roundToInt().coerceAtLeast(0),
                        horizontal = false,
                    )
                }
                if (fallbackHorizontal == null) {
                    fallbackHorizontal = FoldGeometry(
                        dualScreen = true,
                        hingeXDp = 0,
                        hingeWDp = 0,
                        horizontal = true,
                        hingeYDp = (bounds.top / d).roundToInt().coerceAtLeast(0),
                        hingeHDp = (bh / d).roundToInt().coerceAtLeast(0),
                    )
                }
            }
            return fallbackHorizontal ?: FoldGeometry(false, 0, 0)
        }
    }
}
