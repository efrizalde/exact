package exact.android

import android.app.Application
import java.lang.ref.WeakReference
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

/**
 * Instance-owned multi-window host contract (`LLP 1209.010` D1, `LLP 1212.003` D3; `P12`).
 *
 * Brownfield hosts may implement [ExactAppHost] on their own [Application] subclass instead
 * of inheriting [ExactApplication]; zero process-global Kotlin `object` singletons are used.
 */
interface ExactAppHost {
    fun sharedAppHandle(planBytes: ByteArray): Long
    fun nextSessionId(): Long
    fun registerActivity(sessionId: Long, activity: ExactActivity)
    fun unregisterActivity(sessionId: Long)
    fun findActivity(sessionId: Long): ExactActivity?
    fun sharedHttpBackend(): HttpBackend? = null
    /** Mint a one-time random token authorizing internal multi-window Intent extras (`P12`). */
    fun mintInternalLaunchToken(): String? = null
    /** Consume and validate a previously minted internal launch token (single-use). */
    fun consumeInternalLaunchToken(token: String?): Boolean = false
}

/**
 * Default [Application] owning one shared native `ExactApp` handle and live `ExactActivity`
 * session registry per app instance (`LLP 1212.003` D3, `P12`).
 */
open class ExactApplication : Application(), ExactAppHost {
    private val appLock = Any()
    @Volatile
    private var appHandle: Long = 0L
    private val sessionSeq = AtomicLong(1L)
    private val activities = ConcurrentHashMap<Long, WeakReference<ExactActivity>>()
    private val launchTokens = ConcurrentHashMap<String, Long>()
    private val tokenRng = SecureRandom()
    private val httpLock = Any()
    @Volatile
    private var httpBackend: HttpBackend? = null

    override fun mintInternalLaunchToken(): String {
        val now = System.nanoTime()
        if (launchTokens.size >= 32) {
            val cutoff = now - INTERNAL_LAUNCH_TOKEN_TTL_NS
            val it = launchTokens.entries.iterator()
            while (it.hasNext()) {
                if (it.next().value < cutoff) it.remove()
            }
        }
        val raw = ByteArray(24)
        tokenRng.nextBytes(raw)
        val token = Base64.getUrlEncoder().withoutPadding().encodeToString(raw)
        launchTokens[token] = now
        return token
    }

    override fun consumeInternalLaunchToken(token: String?): Boolean {
        if (token.isNullOrEmpty()) return false
        val issuedAt = launchTokens.remove(token) ?: return false
        return (System.nanoTime() - issuedAt) <= INTERNAL_LAUNCH_TOKEN_TTL_NS
    }

    override fun sharedHttpBackend(): HttpBackend {
        val existing = httpBackend
        if (existing != null) return existing
        synchronized(httpLock) {
            val again = httpBackend
            if (again != null) return again
            val created = HttpTransport.createBackend(this)
            httpBackend = created
            return created
        }
    }

    override fun sharedAppHandle(planBytes: ByteArray): Long {
        val existing = appHandle
        if (existing != 0L) return existing
        synchronized(appLock) {
            val again = appHandle
            if (again != 0L) return again
            Native.ensureLoaded()
            val created = if (ROOT_SETTINGS) {
                createApp(planBytes, getSharedPreferences("exact.state", MODE_PRIVATE))
            } else try {
                Native.appCreate(planBytes)
            } catch (_: UnsatisfiedLinkError) {
                0L
            }
            appHandle = created
            return created
        }
    }

    override fun nextSessionId(): Long = sessionSeq.getAndIncrement()

    override fun registerActivity(sessionId: Long, activity: ExactActivity) {
        activities[sessionId] = WeakReference(activity)
    }

    override fun unregisterActivity(sessionId: Long) {
        activities.remove(sessionId)
    }

    override fun findActivity(sessionId: Long): ExactActivity? {
        val live = activities[sessionId]?.get()
        if (live == null || live.isFinishing || live.isDestroyed) {
            activities.remove(sessionId)
            return null
        }
        return live
    }

    override fun onTerminate() {
        val handle = synchronized(appLock) {
            val h = appHandle
            appHandle = 0L
            h
        }
        activities.clear()
        launchTokens.clear()
        val backend = synchronized(httpLock) {
            val b = httpBackend
            httpBackend = null
            b
        }
        backend?.shutdown()
        if (handle != 0L) {
            try {
                Native.appDestroy(handle)
            } catch (_: UnsatisfiedLinkError) {
            }
        }
        super.onTerminate()
    }

    private companion object {
        const val INTERNAL_LAUNCH_TOKEN_TTL_NS = 60_000_000_000L
    }
}
