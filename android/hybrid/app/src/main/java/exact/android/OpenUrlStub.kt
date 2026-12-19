@file:Suppress("NOTHING_TO_INLINE", "UNUSED_PARAMETER")
package exact.android

internal const val EXACT_OPEN_URL = false
internal inline fun urlApp(plan: ByteArray, shared: Long?): Long = shared ?: 0L
internal inline fun ExactActivity.drainOpenUrls(handle: Long, app: Long, crossinline active: () -> Boolean) {}
