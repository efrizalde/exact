package android.content

import android.net.Uri

class ActivityNotFoundException(message: String) : RuntimeException(message)

class Intent(val action: String, val data: Uri) {
    companion object {
        const val ACTION_VIEW = "android.intent.action.VIEW"
    }
}
