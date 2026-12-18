package exact.android

import java.util.Locale
import java.util.TimeZone

/**
 * JVM test suite for `ExactWallClock` time zone offset conversion, broadcast extra resolution,
 * and BCP 47 locale normalization (`LLP 1027.000.000`).
 */
object WallClockTest {
    // 2026-01-15T12:00:00Z (northern winter / standard time)
    private const val WINTER_EPOCH_MS = 1_768_478_400_000L
    // 2026-07-15T12:00:00Z (northern summer / daylight saving time)
    private const val SUMMER_EPOCH_MS = 1_784_116_800_000L

    @JvmStatic
    fun main(args: Array<String>) {
        check(EXACT_WALL_CLOCK) { "full build must compile with EXACT_WALL_CLOCK=true" }
        testTimeZoneOffsets()
        testResolveTimeZoneExtra()
        testLocaleNormalization()
        testFullSampleSnapshot()
        testMissingClockBridge()
        println("WallClockTest passed")
    }

    // This JVM runs the selected Kotlin host without loading the Android library.
    private fun testMissingClockBridge() {
        fun requireMissing(method: String, call: () -> Unit) {
            val failure = runCatching(call).exceptionOrNull()
            check(failure is UnsatisfiedLinkError && "WallClockNative.$method" in failure.message.orEmpty()) {
                "Missing WallClockNative.$method must stop the call, got $failure"
            }
        }
        val window = WindowSample(390f, 844f, 16f, 0f, 0f, 0f, 0f, 0f)
        val waker = object : AuthFenceWaker {
            override fun onAuthFenceWake(): Unit = error("no session was opened")
        }
        requireMissing("create") {
            createWithWallClock(
                byteArrayOf(), 1L, 1L, true, false, "", null, null, null,
                window, TextMeasurer(1f), waker,
            )
        }
        requireMissing("refresh") {
            ExactWallClock.sample(epochMs = WINTER_EPOCH_MS).refresh(1L, 10L)
        }
    }

    private fun testTimeZoneOffsets() {
        val singapore = TimeZone.getTimeZone("Asia/Singapore")
        requireHybridEquals(480.0, ExactWallClock.offsetMinutes(singapore, WINTER_EPOCH_MS), "Asia/Singapore offset")

        val stJohns = TimeZone.getTimeZone("America/St_Johns")
        requireHybridEquals(-210.0, ExactWallClock.offsetMinutes(stJohns, WINTER_EPOCH_MS), "America/St_Johns winter offset")
        requireHybridEquals(-150.0, ExactWallClock.offsetMinutes(stJohns, SUMMER_EPOCH_MS), "America/St_Johns summer DST offset")

        val kathmandu = TimeZone.getTimeZone("Asia/Kathmandu")
        requireHybridEquals(345.0, ExactWallClock.offsetMinutes(kathmandu, WINTER_EPOCH_MS), "Asia/Kathmandu +5:45 offset")

        val utc = TimeZone.getTimeZone("UTC")
        val utcOffset = ExactWallClock.offsetMinutes(utc, WINTER_EPOCH_MS)
        requireHybridEquals(0.0, utcOffset, "UTC offset")
        requireHybridEquals(0L, java.lang.Double.doubleToRawLongBits(utcOffset), "UTC offset must be +0.0")
    }

    private fun testResolveTimeZoneExtra() {
        val fallback = TimeZone.getTimeZone("Asia/Singapore")
        requireHybridEquals(
            "America/St_Johns",
            ExactWallClock.resolveTimeZone("America/St_Johns", fallback).id,
            "valid broadcast extra overrides fallback",
        )
        requireHybridEquals(
            "Asia/Singapore",
            ExactWallClock.resolveTimeZone(null, fallback).id,
            "null extra uses fallback",
        )
        requireHybridEquals(
            "Asia/Singapore",
            ExactWallClock.resolveTimeZone("   ", fallback).id,
            "blank extra uses fallback",
        )
        requireHybridEquals(
            "Asia/Singapore",
            ExactWallClock.resolveTimeZone("Bogus/Zone", fallback).id,
            "unknown zone extra falls back instead of returning GMT",
        )
        requireHybridEquals(
            "UTC",
            ExactWallClock.resolveTimeZone("UTC", fallback).id,
            "explicit UTC extra is accepted",
        )
    }

    private fun testLocaleNormalization() {
        requireHybridEquals("en-SG", ExactWallClock.normalizeLanguageTag(Locale.forLanguageTag("en-SG")), "en-SG tag")
        requireHybridEquals("en-US", ExactWallClock.normalizeLanguageTag(Locale.forLanguageTag("en-US")), "en-US tag")
        requireHybridEquals("zh-Hans-CN", ExactWallClock.normalizeLanguageTag(Locale.forLanguageTag("zh-Hans-CN")), "zh-Hans-CN tag")
        requireHybridEquals("", ExactWallClock.normalizeLanguageTag(Locale.ROOT), "Locale.ROOT (und) becomes empty")
    }

    private fun testFullSampleSnapshot() {
        val sg = ExactWallClock.sample(
            epochMs = WINTER_EPOCH_MS,
            timeZone = TimeZone.getTimeZone("Asia/Singapore"),
            displayLocale = Locale.forLanguageTag("en-SG"),
            formatLocale = Locale.forLanguageTag("en-SG"),
        )
        requireHybridEquals(WINTER_EPOCH_MS.toDouble(), sg.epochMs, "Singapore epochMs")
        requireHybridEquals(480.0, sg.utcOffsetMinutes, "Singapore utcOffsetMinutes")
        requireHybridEquals("Asia/Singapore", sg.timeZone, "Singapore timeZone")
        requireHybridEquals("en-SG", sg.locale, "Singapore locale")
        requireHybridEquals("en-SG", sg.formatLocale, "Singapore formatLocale")

        val split = ExactWallClock.sample(
            epochMs = WINTER_EPOCH_MS,
            timeZone = TimeZone.getTimeZone("America/St_Johns"),
            displayLocale = Locale.forLanguageTag("en-CA"),
            formatLocale = Locale.forLanguageTag("fr-CA"),
        )
        requireHybridEquals(-210.0, split.utcOffsetMinutes, "St_Johns utcOffsetMinutes")
        requireHybridEquals("America/St_Johns", split.timeZone, "St_Johns timeZone")
        requireHybridEquals("en-CA", split.locale, "St_Johns display locale")
        requireHybridEquals("fr-CA", split.formatLocale, "St_Johns format locale")
    }
}
