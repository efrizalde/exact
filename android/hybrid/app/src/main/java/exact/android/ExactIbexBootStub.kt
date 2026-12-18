package exact.android

import android.content.res.AssetManager

/**
 * Zero-cost session boot helper compiled into Android APKs with no `app.ibc` (`P9`).
 * Replaced by `ibex/ExactIbexBoot.kt` when `assets/app.ibc` is packaged (`--features ibex-carrier`).
 */
internal object ExactIbexBoot {
    fun createSessionHandle(
        @Suppress("UNUSED_PARAMETER") assets: AssetManager,
        sharedApp: Long,
        sidArg: Long,
        primaryArg: Boolean,
        rootedArg: Boolean,
        initialUrl: String,
        savedNav: ByteArray?,
        plan: ByteArray,
        keptBytes: ByteArray?,
        window: WindowSample,
        measurer: TextMeasurer,
        waker: AuthFenceWaker,
    ): Long {
        if (EXACT_WALL_CLOCK) return createWithWallClock(
            plan, sharedApp, sidArg, primaryArg, rootedArg, initialUrl, savedNav, keptBytes,
            null, window, measurer, waker,
        )
        val (width, height, font, top, right, bottom, left) = window
        val created = if (sharedApp != 0L) {
            try {
                Native.createInApp(
                    sharedApp, sidArg, primaryArg, rootedArg, initialUrl,
                    savedNav, keptBytes,
                    width, height, font, top, right, bottom, left,
                    measurer, waker,
                )
            } catch (_: UnsatisfiedLinkError) {
                0L
            }
        } else {
            0L
        }
        if (created != 0L) return created
        if (ROOT_SETTINGS) error("Persisted state requires a shared Android app session")
        if (keptBytes != null) {
            return try {
                Native.createWithKept(
                    plan, keptBytes,
                    width, height, font, top, right, bottom, left,
                    measurer,
                )
            } catch (_: UnsatisfiedLinkError) {
                Native.create(
                    plan, width, height, font, top, right, bottom, left, measurer,
                )
            }
        }
        return Native.create(
            plan, width, height, font, top, right, bottom, left, measurer,
        )
    }
}
