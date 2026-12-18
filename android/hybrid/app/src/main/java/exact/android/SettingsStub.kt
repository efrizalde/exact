package exact.android

internal const val ROOT_SETTINGS = false

@Suppress("UNUSED_PARAMETER")
internal fun createApp(plan: ByteArray, preferences: android.content.SharedPreferences): Long =
    error("Root settings were not selected")
