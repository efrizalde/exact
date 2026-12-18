package exact.android

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.time.LocalDate
import java.util.Locale

internal fun testPickerButtons(emptyScene: () -> ByteArray) {
    val today = LocalDate.of(2026, 4, 12)
    val date = PickerValue("2026-04-12", null, null)
    requireHybridEquals("Apr 12, 2026", date.caption(Locale.US), "localized date")
    requireHybridEquals("2027-04-14", date.dateResult(2027, 3, 14), "zero-based picker month")
    requireHybridEquals("2024-02-29", date.dateResult(2024, 1, 29), "leap day")
    for (raw in listOf("", "2026-02-29", "2026-4-12", "0000-01-01", "2026-04-12T00:00")) {
        val invalid = date.copy(raw = raw)
        requireHybridEquals(null, invalid.caption(Locale.US), "no fabricated value for $raw")
        requireHybridEquals(today, invalid.day(today), "open invalid date on today")
    }
    val bounded = date.copy(min = LocalDate.of(2027, 1, 1), max = LocalDate.of(2027, 12, 31))
    requireHybridEquals("2027-01-01", bounded.day(today).toString(), "initial minimum")
    requireHybridEquals(null, bounded.dateResult(2028, 0, 1), "past maximum")
    requireHybridEquals(null, bounded.dateResult(2026, 11, 31), "before minimum")
    requireHybridEquals(null, bounded.dateResult(2027, 1, 29), "invalid calendar date")
    requireHybridEquals("2027-12-31", bounded.dateResult(2027, 11, 31), "inclusive maximum")
    requireHybridEquals("2027-04-14", bounded.copy(max = today).dateResult(2027, 3, 14), "reversed dates")
    requireHybridEquals("2027-01-01", bounded.copy(max = bounded.min).day(today).toString(), "single day")

    fun delta(value: String, whole: Boolean, min: Int = Int.MIN_VALUE): ByteArray {
        val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
        fun string(text: String) {
            val bytes = text.toByteArray()
            buf.putInt(bytes.size).put(bytes)
        }
        buf.putLong(if (whole) 1L else 2L).putInt(1).put(if (whole) 1.toByte() else 0.toByte())
        buf.putInt(1).putInt(7).putInt(0).putInt(0) // root, removals, renewals
        buf.putInt(1).putInt(7)
        val mask = MASK_TEXT_STR or MASK_META_STR
        buf.put((if (whole) mask or MASK_GEOM else mask).toByte())
        if (whole) {
            buf.putInt(4).put(KIND_BUTTON.toByte()).put(ROLE_NONE.toByte())
            buf.putInt(FLAG_PRESSABLE).putInt(0)
            buf.putFloat(0f).putFloat(0f).putFloat(150f).putFloat(44f).put(0.toByte())
        }
        string(value)
        string("Date")
        string("date")
        string("")
        string("")
        buf.put(2.toByte()).putInt(min).putInt(Int.MIN_VALUE)
        repeat(4) { buf.putInt(0) }
        return buf.array().copyOf(buf.position())
    }

    val scene = SceneState()
    scene.applyDelta(delta(date.raw, true))
    val node = scene.nodes.getValue(7)
    val caption = date.caption(Locale.getDefault())
    requireHybridEquals(caption, scene.buttonCaption(node).title.toString(), "display on mount")
    requireHybridEquals("Date, $caption", node.label, "accessible name and value")
    requireHybridEquals("android.widget.Button", accessibilityClassNameOf(node), "picker role")
    val hit = hitTestScene(scene, 0, { null }, 75f, 22f)
    requireHybridEquals(7, hit.pressableId, "center press")
    fun tap() = scene.beginPicker(hit.pressableId, hit.pressableGen)
    for (flag in listOf(FLAG_DISABLED, FLAG_FIELD_READONLY, FLAG_COVERED)) {
        node.flags = FLAG_PRESSABLE or flag
        check(tap() == null)
    }
    node.flags = FLAG_PRESSABLE
    var dismissed = 0
    val open = checkNotNull(tap())
    open.dismiss = { dismissed++ }
    requireHybridEquals(date, open.value, "captured value")
    scene.applyDelta(delta(date.raw, false))
    check(open.live() && dismissed == 0)
    scene.applyDelta(delta(date.raw, false, 20819))
    check(!open.live() && dismissed == 1 && scene.activePicker == null)
    requireHybridEquals(caption, node.text, "new bounds keep the authored value visible")
    val next = checkNotNull(tap())
    next.dismiss = { dismissed++ }
    val result = checkNotNull(date.dateResult(2027, 3, 14))
    scene.applyDelta(delta(result, false))
    check(!next.live() && dismissed == 2)
    val updated = date.copy(raw = result).caption(Locale.getDefault())
    requireHybridEquals(updated, scene.buttonCaption(node).title.toString(), "incremental date update")
    requireHybridEquals("Date, $updated", node.label, "updated readout")
    scene.applyDelta(delta("", false))
    requireHybridEquals("—", node.text, "empty caption")
    val rebound = checkNotNull(tap())
    node.generation++
    scene.reconcilePicker()
    check(!rebound.live() && scene.activePicker == null)
    val removed = checkNotNull(scene.beginPicker(node.id, node.generation))
    removed.dismiss = { dismissed++ }
    scene.applyDelta(emptyScene())
    check(scene.pickers.isEmpty() && !removed.live() && dismissed == 3)
    scene.applyDelta(delta(date.raw, true))
    val reset = checkNotNull(tap())
    reset.dismiss = { dismissed++ }
    scene.resetOnDecodeFailure()
    check(scene.pickers.isEmpty() && !reset.live() && dismissed == 4)
    scene.applyDelta(delta(date.raw, true))
    check(scene.activePicker == null)
    val blocked = checkNotNull(tap())
    blocked.dismiss = { dismissed++ }
    scene.nodes.getValue(7).flags = FLAG_PRESSABLE or FLAG_DISABLED
    scene.reconcilePicker()
    check(!blocked.live() && dismissed == 5 && scene.activePicker == null)
}
