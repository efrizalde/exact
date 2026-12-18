package exact.android

import android.util.DisplayMetrics
import android.util.TypedValue

typealias WindowFont = Float

@Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
internal inline fun windowFont(dm: DisplayMetrics, previous: WindowSample?): WindowFont =
    TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 16f, dm) / dm.density
