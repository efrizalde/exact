package exact.android

import android.content.ActivityNotFoundException
import android.content.Intent
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder

class ExactActivity {
    val packageName = "org.exact.settings"
    val isDestroyed = false
    var isFinishing = false
    var onLaunch: (Intent) -> Unit = {}
    val launched = mutableListOf<Pair<String, String>>()
    var posted: MutableList<Runnable>? = null
    fun postOwnerResult(action: Runnable) {
        posted?.add(action) ?: action.run()
    }
    fun startActivity(intent: Intent) {
        onLaunch(intent)
        launched.add(intent.action to intent.data.text)
    }
}

interface AuthFenceWaker {
    fun onAuthFenceWake()
}

object Native {
    @JvmStatic external fun takeDelta(h: Long): ByteArray?
    @JvmStatic external fun inFlightSeq(h: Long): Long
    @JvmStatic external fun acknowledgeDelta(h: Long, seq: Long, rev: Long, gen: Int): Boolean
    @JvmStatic external fun refuseDelta(h: Long, seq: Long, rev: Long, gen: Int): Boolean
    @JvmStatic external fun press(h: Long, rev: Long, node: Int, gen: Int, now: Long): Boolean
    @JvmStatic external fun destroy(h: Long)
    @JvmStatic external fun appCreate(plan: ByteArray): Long
    @JvmStatic external fun appDestroy(app: Long)
    @JvmStatic external fun appAuthEpoch(app: Long): Long
    @JvmStatic external fun createInApp(app: Long, session: Long, primary: Boolean, rooted: Boolean, url: String,
        nav: ByteArray?, kept: ByteArray?, width: Float, height: Float, font: Float,
        top: Float, right: Float, bottom: Float, left: Float, measurer: Any, waker: AuthFenceWaker): Long
}

object OpenUrlTest {
    @Suppress("UNUSED_PARAMETER")
    fun measure(text: String, size: Float, weight: Int, family: Int, italic: Boolean,
        line: Float, tabular: Boolean, max: Float, maxLines: Int, out: FloatArray) {
        floatArrayOf(50f, 20f, 16f).copyInto(out)
    }

    // Inline-text products use this entry point even for the plain button label.
    fun measureRuns(text: String, size: Float, weight: Int, family: Int, italic: Boolean,
        line: Float, tabular: Boolean, max: Float, maxLines: Int, out: FloatArray, runs: ByteArray?) {
        check(runs == null)
        measure(text, size, weight, family, italic, line, tabular, max, maxLines, out)
    }

    @JvmStatic fun main(args: Array<String>) {
        for (scheme in listOf("http", "https", "mailto", "tel", "editor", "own+app")) {
            check(openUrlScheme(scheme.uppercase() + "://example.com") == scheme)
        }
        check(openUrlScheme("app-settings:") == "app-settings")
        check(openUrlScheme("https://例え.test:8443/🚀") == "https")
        check(openUrlScheme("http://[::1]:80/") == "http")
        check(openUrlScheme("tel:+123") == "tel")
        val invalid = listOf(
            "/relative", "APP-SETTINGS:", "app-settings://other", "1bad:x", "https://%zz",
            "https:example.com", "http:/missing", "https://:443", "https://example.com:bad",
            "https://example.com:65536", "http://example.com:-1", "http://example.com:+80",
            "https://例え.test:bad", "tel:%20",
        ) + (prohibited + "unknown").map { it.uppercase() + ":payload" }
        val accepted = invalid.filter { openUrlScheme(it) != null }
        check(accepted.isEmpty()) { "Unexpectedly accepted $accepted" }
        System.load(args[0])
        val waker = object : AuthFenceWaker {
            override fun onAuthFenceWake() {}
        }
        val signedOut = setOf("sign-out", "sign-out-queued")
        val ids = args.drop(2).map { it.toInt() }
        for (mode in listOf("command", "ack", "refuse", "pause", "finish", "errors") + signedOut) {
            val plan = File(args[1], if (mode == "command") "command.plan" else "update.plan").readBytes()
            val app = urlApp(plan, null)
            check(app != 0L && urlApp(plan, app) == app && Native.appAuthEpoch(app) == 0L)
            val h = Native.createInApp(app, 1, true, false, "/", null, null, 390f, 844f, 16f, 0f, 0f, 0f, 0f, this, waker)
            try {
                check(h != 0L)
                val activity = ExactActivity()
                var active = true
                fun drain() = activity.drainOpenUrls(h, app) { active }
                if (mode == "finish") activity.onLaunch = { activity.isFinishing = true }
                if (mode == "errors") activity.onLaunch = { intent ->
                    val data = intent.data.text
                    if (data.startsWith("package:")) throw ActivityNotFoundException(data)
                    if (data.startsWith("https:")) throw SecurityException(data)
                }
                fun delta() = ByteBuffer.wrap(checkNotNull(Native.takeDelta(h))).order(ByteOrder.LITTLE_ENDIAN)
                fun signOut(rev: Long) {
                    check(Native.press(h, rev, ids[2], ids[3], 20))
                    check(Native.appAuthEpoch(app) == 1L) { "sign-out left epoch ${Native.appAuthEpoch(app)}" }
                }
                val first = delta()
                val rev = first.long
                val gen = first.int
                check(Native.acknowledgeDelta(h, Native.inFlightSeq(h), rev, gen))
                check(Native.press(h, rev, ids[0], ids[1], 10))
                if (mode == "command") {
                    check(Native.takeDelta(h) == null)
                } else {
                    val frame = delta()
                    val seq = Native.inFlightSeq(h)
                    val revision = frame.long
                    val generation = frame.int
                    check(!Native.acknowledgeDelta(h, seq + 1, revision, generation))
                    drain()
                    check(activity.launched.isEmpty())
                    if (mode != "refuse") {
                        check(Native.acknowledgeDelta(h, seq, revision, generation))
                    } else {
                        check(Native.refuseDelta(h, seq, revision, generation))
                    }
                    if (mode == "sign-out") signOut(revision)
                    if (mode == "sign-out-queued" || mode == "pause") {
                        val queued = mutableListOf<Runnable>()
                        activity.posted = queued
                        drain()
                        activity.posted = null
                        check(queued.size == 1) { "drain queued ${queued.size}" }
                        if (mode == "pause") active = false else signOut(revision)
                        queued.forEach(Runnable::run)
                        active = true
                    }
                }
                drain()
                drain()
                val expected = listOf(
                    "android.settings.APPLICATION_DETAILS_SETTINGS" to "package:org.exact.settings",
                    "android.intent.action.VIEW" to "https://example.com",
                    "android.intent.action.VIEW" to "editor://item/🚀",
                )
                val delivered = when (mode) {
                    "refuse", "pause", in signedOut -> emptyList()
                    "finish" -> expected.take(1)
                    "errors" -> expected.takeLast(1)
                    else -> expected
                }
                check(activity.launched == delivered) { "$mode delivered ${activity.launched}" }
            } finally {
                Native.destroy(h)
                Native.appDestroy(app)
            }
        }
    }
}
