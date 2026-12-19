@file:Suppress("NOTHING_TO_INLINE")

package exact.android

import android.widget.EditText

internal const val EXACT_FIELD_SIZING_ENABLED: Boolean = false
internal typealias GrowingEditText = ExactFieldHost.ExactEditText

internal inline fun syncGrowingField(
    @Suppress("UNUSED_PARAMETER") node: SceneNode,
    @Suppress("UNUSED_PARAMETER") edit: EditText,
    @Suppress("UNUSED_PARAMETER") density: Float,
) {}

internal inline fun textareaLineLimit(edit: EditText, innerHeight: Int): Int =
    if (innerHeight < 2 * edit.lineHeight) 1 else Int.MAX_VALUE
