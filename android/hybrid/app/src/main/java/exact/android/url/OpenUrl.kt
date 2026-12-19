package exact.android

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.util.Log
import java.net.IDN
import java.net.URI
import java.net.URISyntaxException

internal const val EXACT_OPEN_URL = true

// Even a host without ExactApplication needs an epoch that the UI can read after posting.
internal fun urlApp(plan: ByteArray, shared: Long?): Long {
    val app = shared ?: Native.appCreate(plan)
    check(app != 0L) { "URL delivery requires an Android app session" }
    return app
}

internal object OpenUrlNative {
    @JvmStatic external fun take(handle: Long, epoch: Long): Array<String>?
}

private fun hasWebHost(uri: URI): Boolean {
    if (uri.host != null) return uri.port <= 65535
    // URI leaves international host names unparsed. Validate the ASCII form
    // with the same port rules, then pass the original URL to Android.
    val server = uri.rawAuthority?.substringAfter('@') ?: return false
    val host = server.substringBefore(':')
    if (host.all { it.code < 128 }) return false
    return try {
        val ascii = IDN.toASCII(host, IDN.USE_STD3_ASCII_RULES)
        val parsed = URI.create("https://$ascii${server.removePrefix(host)}")
        parsed.host != null && parsed.port <= 65535
    } catch (_: IllegalArgumentException) {
        false
    }
}

internal fun openUrlScheme(text: String): String? {
    if (text == "app-settings:") return "app-settings"
    val uri = try {
        URI(text)
    } catch (_: URISyntaxException) {
        return null
    }
    val scheme = uri.scheme?.lowercase() ?: return null
    if (uri.schemeSpecificPart.isNullOrBlank()) return null
    return when (scheme) {
        "http", "https" -> scheme.takeIf { hasWebHost(uri) }
        "mailto", "tel" -> scheme
        "file", "filesystem", "javascript", "vbscript", "data", "blob", "about", "view-source",
        "jar", "intent", "content", "chrome", "app", "doc", "app-settings" -> null
        else -> scheme.takeIf { it in openUrlGrants }
    }
}

internal fun ExactActivity.drainOpenUrls(handle: Long, app: Long, active: () -> Boolean) {
    val epoch = Native.appAuthEpoch(app)
    val urls = OpenUrlNative.take(handle, epoch) ?: return
    postOwnerResult {
        for (text in urls) {
            if (!active() || isDestroyed || isFinishing) return@postOwnerResult
            if (epoch != Native.appAuthEpoch(app)) return@postOwnerResult
            val scheme = openUrlScheme(text)
            if (scheme == null) {
                Log.w("Exact", "URL refused. Check open_url.schemes in app.json.")
                continue
            }
            val intent = if (scheme == "app-settings") {
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))
            } else {
                Intent(Intent.ACTION_VIEW, Uri.parse(text).normalizeScheme())
            }
            // URLs and Android exception messages can contain credentials.
            try {
                startActivity(intent)
            } catch (_: ActivityNotFoundException) {
                Log.w("Exact", "No app handles the $scheme URL. Install a handler.")
            } catch (_: SecurityException) {
                Log.w("Exact", "Android refused the $scheme URL. Check handler permissions.")
            }
        }
    }
}
