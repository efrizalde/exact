package exact.android

import android.util.DisplayMetrics
import android.util.TypedValue

typealias WindowFont = IntArray

internal fun windowFont(dm: DisplayMetrics, previous: WindowSample?): WindowFont {
    // Keep the array identity for equal samples so a layout callback cannot cause another resize.
    val old = previous?.font
    var next: IntArray? = null
    for (i in materialSp.indices) {
        val px = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, materialSp[i].toFloat(), dm)
        val bits = (px / dm.density).toRawBits()
        if (old == null || bits != old[i]) {
            if (next == null) next = old?.copyOf() ?: IntArray(materialSp.size)
            next[i] = bits
        }
    }
    return next ?: checkNotNull(old)
}
