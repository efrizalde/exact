package exact.android

import android.content.res.AssetManager

/**
 * Opt-in JNI bridge for precompiled `app.ibc` session boot (`LLP 1208`). Linked only into APKs
 * packaging `assets/app.ibc` (`--features ibex-carrier`) so non-IBC APKs carry zero IBC JNI
 * symbols in DEX or `libexact_android.so` (`P9`).
 */
internal object IbexNative {
    @JvmStatic external fun createWithKeptAndIbc(
        plan: ByteArray,
        kept: ByteArray?,
        ibc: ByteArray,
        width: Float,
        height: Float,
        font: WindowFont,
        insetTop: Float,
        insetRight: Float,
        insetBottom: Float,
        insetLeft: Float,
        measurer: TextMeasurer,
    ): Long

    @JvmStatic external fun createInAppWithIbc(
        appHandle: Long,
        sessionId: Long,
        isPrimary: Boolean,
        rooted: Boolean,
        initialUrl: String,
        savedNav: ByteArray?,
        kept: ByteArray?,
        ibc: ByteArray,
        width: Float,
        height: Float,
        font: WindowFont,
        insetTop: Float,
        insetRight: Float,
        insetBottom: Float,
        insetLeft: Float,
        measurer: TextMeasurer,
        waker: AuthFenceWaker,
    ): Long
}

/**
 * Fail-closed session boot loader for Android APKs packaging `assets/app.ibc` (`P9`, `P13`).
 */
internal object ExactIbexBoot {
    fun createSessionHandle(
        assets: AssetManager,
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
        val ibcBytes = assets.open("app.ibc").use { it.readBytes() }
        check(ibcBytes.isNotEmpty()) { "assets/app.ibc is empty" }
        if (EXACT_WALL_CLOCK) return createWithWallClock(
            plan, sharedApp, sidArg, primaryArg, rootedArg, initialUrl, savedNav, keptBytes,
            ibcBytes, window, measurer, waker,
        )
        val (width, height, font, top, right, bottom, left) = window
        if (sharedApp != 0L) {
            val created = IbexNative.createInAppWithIbc(
                sharedApp, sidArg, primaryArg, rootedArg, initialUrl,
                savedNav, keptBytes, ibcBytes,
                width, height, font, top, right, bottom, left,
                measurer, waker,
            )
            if (ROOT_SETTINGS) check(created != 0L) { "Could not open the persisted app session" }
            return created
        }
        if (ROOT_SETTINGS) error("Persisted state requires a shared Android app session")
        return IbexNative.createWithKeptAndIbc(
            plan, keptBytes, ibcBytes,
            width, height, font, top, right, bottom, left,
            measurer,
        )
    }
}
