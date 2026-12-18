package exact.android

import android.app.Activity
import android.app.DatePickerDialog
import java.nio.ByteBuffer
import java.time.DateTimeException
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

internal const val DATE_PICKERS = true

// Only products with date inputs add this state to the scene.
open class ExactPickerHost {
    internal val pickers = HashMap<Int, PickerValue>()
    internal var activePicker: PickerRequest? = null

    internal fun clearPickers() = pickers.clear()
    internal fun removePicker(id: Int) { pickers.remove(id) }

    internal fun readPicker(node: SceneNode, buf: ByteBuffer) {
        check(node.kind == KIND_BUTTON)
        fun bound() = buf.int.takeUnless { it == Int.MIN_VALUE }?.let { LocalDate.ofEpochDay(it.toLong()) }
        val picker = PickerValue(node.text, bound(), bound())
        pickers[node.id] = picker
        node.text = picker.caption(Locale.getDefault()) ?: node.placeholder.ifEmpty { "—" }
        if (node.label.isNotEmpty()) node.label = "${node.label}, ${node.text}"
    }

    internal fun dismissPicker() {
        val current = activePicker ?: return
        activePicker = null
        current.dismiss?.invoke()
    }

    internal fun reconcilePicker() {
        if (activePicker?.live?.invoke() == false) dismissPicker()
    }
}

internal data class PickerValue(val raw: String, val min: LocalDate?, val max: LocalDate?) {
    // Match the engine's rule for a maximum earlier than the minimum.
    private val upper = max?.takeIf { min == null || it >= min }
    private val parsed = try {
        if (raw.length == 10) LocalDate.parse(raw).takeIf { it.year > 0 } else null
    } catch (_: DateTimeException) {
        null
    }

    fun day(today: LocalDate): LocalDate = (parsed ?: today).coerceIn(min, upper)

    // A changed bound constrains the dialog, but only a commit changes the caption.
    fun caption(locale: Locale): String? = parsed?.let {
        DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(locale).format(it)
    }

    fun dateResult(year: Int, month: Int, day: Int): String? {
        val value = try {
            LocalDate.of(year, month + 1, day)
        } catch (_: DateTimeException) {
            return null
        }
        return value.takeIf { it.year in 1..9999 && it == it.coerceIn(min, upper) }?.toString()
    }

    fun dateDialog(activity: Activity, theme: Int, commit: (String) -> Unit): DatePickerDialog {
        val start = day(LocalDate.now())
        val dialog = DatePickerDialog(
            activity, theme, { _, y, m, d -> dateResult(y, m, d)?.let(commit) },
            start.year, start.monthValue - 1, start.dayOfMonth,
        )
        val picker = dialog.datePicker
        val zone = ZoneId.systemDefault()
        // Expand the platform range before narrowing either end. Bounds are local days.
        val first = (min ?: start).atStartOfDay(zone).toInstant().toEpochMilli()
        val last = (upper ?: start).atStartOfDay(zone).toInstant().toEpochMilli()
        if (first < picker.minDate) picker.minDate = first
        if (upper != null || last > picker.maxDate) picker.maxDate = last
        if (min != null) picker.minDate = first
        dialog.updateDate(start.year, start.monthValue - 1, start.dayOfMonth)
        return dialog
    }
}

internal class PickerRequest(val value: PickerValue, val live: () -> Boolean) {
    var dismiss: (() -> Unit)? = null
}

internal fun SceneState.beginPicker(id: Int, gen: Int): PickerRequest? {
    val value = pickers[id] ?: return null
    val sceneGeneration = generation
    val request = PickerRequest(value) {
        val node = nodes[id]
        generation == sceneGeneration && node != null && node.generation == gen &&
            !node.isDisabled && !node.isFieldReadonly && node.isPressable && !node.isPointerNone &&
            !isHiddenByCoverOrInert(id) && pickers[id] == value
    }
    if (!request.live()) return null
    dismissPicker()
    activePicker = request
    return request
}

internal fun SceneState.showPicker(
    activity: Activity,
    id: Int,
    generation: Int,
    dark: Boolean,
    commit: (String) -> Unit,
): Boolean {
    val request = beginPicker(id, generation) ?: return id in pickers
    val theme = if (dark) {
        android.R.style.Theme_DeviceDefault_Dialog_Alert
    } else {
        android.R.style.Theme_DeviceDefault_Light_Dialog_Alert
    }
    val dialog = request.value.dateDialog(activity, theme) { value ->
        if (activePicker === request && request.live() && !activity.isDestroyed && !activity.isFinishing) {
            activePicker = null
            commit(value)
        }
    }
    request.dismiss = dialog::dismiss
    dialog.setOnDismissListener { if (activePicker === request) activePicker = null }
    dialog.show()
    return true
}
