package exact.android

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import java.util.Locale
import java.util.TimeZone

internal const val EXACT_WALL_CLOCK = true
internal typealias WallClockSlot = ExactWallClock

internal fun wallClockHost(
    context: Context,
    owner: OwnerGate,
    handleProvider: () -> Long,
    elapsedMs: () -> Long,
    onChanged: () -> Unit,
): WallClockSlot = ExactWallClock(context, owner, handleProvider, elapsedMs, onChanged)

// The launch sample belongs to this open, even if the native session refuses the plan.
internal fun createWithWallClock(
    plan: ByteArray, sharedApp: Long, sid: Long, primary: Boolean, rooted: Boolean,
    initialUrl: String, savedNav: ByteArray?, kept: ByteArray?, ibc: ByteArray?,
    window: WindowSample, measurer: TextMeasurer, waker: AuthFenceWaker,
): Long {
    if (ROOT_SETTINGS) check(sharedApp != 0L) { "Persisted state requires a shared Android app session" }
    val clock = ExactWallClock.sample()
    val created = WallClockNative.create(
        plan, sharedApp, sid, primary, rooted, initialUrl, savedNav, kept, ibc,
        window.width, window.height, window.font, window.top, window.right, window.bottom, window.left,
        measurer, waker, clock.epochMs, clock.utcOffsetMinutes, clock.timeZone, clock.locale, clock.formatLocale,
    )
    check(created != 0L) { "Could not open the Android clock session" }
    return created
}

internal object WallClockNative {
    @JvmStatic external fun create(
        plan: ByteArray, sharedApp: Long, sid: Long, primary: Boolean, rooted: Boolean,
        initialUrl: String, savedNav: ByteArray?, kept: ByteArray?, ibc: ByteArray?,
        width: Float, height: Float, font: WindowFont, top: Float, right: Float, bottom: Float, left: Float,
        measurer: TextMeasurer, waker: AuthFenceWaker,
        epochMs: Double, utcOffsetMinutes: Double, timeZone: String, locale: String, formatLocale: String,
    ): Long

    @JvmStatic external fun refresh(
        handle: Long,
        nowMs: Long,
        epochMs: Double,
        utcOffsetMinutes: Double,
        timeZone: String,
        locale: String,
        formatLocale: String,
    ): Boolean
}

internal data class WallClockSnapshot(
    val epochMs: Double,
    val utcOffsetMinutes: Double,
    val timeZone: String,
    val locale: String,
    val formatLocale: String,
) {
    fun refresh(handle: Long, nowMs: Long): Boolean =
        WallClockNative.refresh(handle, nowMs, epochMs, utcOffsetMinutes, timeZone, locale, formatLocale)
}

/** Refresh a live session on time, zone and locale changes and after a pause (LLP 1027.000.000). */
internal class ExactWallClock(
    private val context: Context,
    private val owner: OwnerGate,
    private val handleProvider: () -> Long,
    private val elapsedMs: () -> Long,
    private val onChanged: () -> Unit,
) {
    @Volatile private var destroyed = false
    private var pausedOnce = false
    private var receiver: BroadcastReceiver? = null

    fun register() {
        if (destroyed || receiver != null) return
        val r = object : BroadcastReceiver() {
            override fun onReceive(ctx: Context?, intent: Intent?) {
                val overrideZone = if (intent?.action == Intent.ACTION_TIMEZONE_CHANGED) {
                    intent.getStringExtra("time-zone")?.takeIf { it.isNotBlank() }
                } else {
                    null
                }
                postRefresh(overrideZone)
            }
        }
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_TIMEZONE_CHANGED)
            addAction(Intent.ACTION_TIME_CHANGED)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            context.registerReceiver(r, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("DEPRECATION", "UnspecifiedRegisterReceiverFlag")
            context.registerReceiver(r, filter)
        }
        receiver = r
    }

    fun onPause() {
        pausedOnce = true
    }

    fun onResume() {
        if (pausedOnce) {
            postRefresh()
        }
    }

    fun onConfigurationChanged() {
        postRefresh()
    }

    fun onDestroy() {
        destroyed = true
        val r = receiver ?: return
        receiver = null
        try {
            context.unregisterReceiver(r)
        } catch (_: IllegalArgumentException) {
        }
    }

    private fun postRefresh(overrideZoneId: String? = null) {
        if (destroyed) return
        owner.post {
            if (destroyed || owner.isClosed()) return@post
            val h = handleProvider()
            if (h == 0L) return@post
            val snapshot = sample(timeZone = resolveTimeZone(overrideZoneId))
            if (snapshot.refresh(h, elapsedMs())) onChanged()
        }
    }

    internal companion object {
        /**
         * Prefer the `time-zone` extra from `ACTION_TIMEZONE_CHANGED` when it names a valid zone
         * so an in-process broadcast never races with `TimeZone.getDefault()` updates.
         */
        fun resolveTimeZone(
            overrideId: String?,
            fallback: TimeZone = TimeZone.getDefault(),
        ): TimeZone {
            val id = overrideId?.trim()?.takeIf { it.isNotEmpty() } ?: return fallback
            val resolved = TimeZone.getTimeZone(id)
            return if (
                resolved.id == id ||
                id.equals("GMT", ignoreCase = true) ||
                id.equals("UTC", ignoreCase = true)
            ) {
                resolved
            } else {
                fallback
            }
        }

        /** Minutes east of UTC for `timeZone` at `epochMs` (e.g. `+480.0` for `Asia/Singapore`). */
        fun offsetMinutes(timeZone: TimeZone, epochMs: Long): Double {
            val minutes = timeZone.getOffset(epochMs).toDouble() / 60_000.0
            return if (minutes == 0.0) 0.0 else minutes
        }

        /** Normalize a Java `Locale` to a BCP 47 tag, returning empty when undetermined (`und`). */
        fun normalizeLanguageTag(locale: Locale): String {
            val tag = locale.toLanguageTag()
            if (tag.isEmpty() || tag.equals("und", ignoreCase = true)) return ""
            return tag
        }

        /** Capture the current wall-clock, time zone, and display/format locales. */
        fun sample(
            epochMs: Long = System.currentTimeMillis(),
            timeZone: TimeZone = TimeZone.getDefault(),
            displayLocale: Locale = Locale.getDefault(Locale.Category.DISPLAY),
            formatLocale: Locale = Locale.getDefault(Locale.Category.FORMAT),
        ): WallClockSnapshot = WallClockSnapshot(
            epochMs = epochMs.toDouble(),
            utcOffsetMinutes = offsetMinutes(timeZone, epochMs),
            timeZone = timeZone.id ?: "",
            locale = normalizeLanguageTag(displayLocale),
            formatLocale = normalizeLanguageTag(formatLocale),
        )
    }
}
