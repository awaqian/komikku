package eu.kanade.tachiyomi.network.interceptor

import okhttp3.Interceptor
import okhttp3.Response
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

/**
 * Per-domain TCP-AIMD adaptive rate limiter for OkHttp.
 *
 * Prevents Cloudflare challenge storms and HTTP 429/503 bursts during Global Library
 * Updates and Mass Downloads by pacing requests per host and backing off automatically
 * when a host signals throttling (`429`, `503`, or `cf-mitigated: challenge`).
 *
 * Delegates pacing calculations to the native Rust engine when [nativeBridge] is wired
 * from `App.onCreate()`, falling back cleanly to an in-JVM AIMD map otherwise.
 */
class AdaptiveRateLimitInterceptor : Interceptor {

    interface AimdBridge {
        fun acquireWaitMs(host: String, nowMs: Long): Long
        fun reportOutcome(
            host: String,
            statusCode: Int,
            isCfChallenge: Boolean,
            retryAfterMs: Long?,
            nowMs: Long,
        )
    }

    private data class HostState(
        var intervalMs: Long = 40L,
        var nextAllowedMs: Long = 0L,
        var cleanStreak: Int = 0,
    )

    private val fallbackHosts = ConcurrentHashMap<String, HostState>()

    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val host = request.url.host.lowercase()
        val now = System.currentTimeMillis()

        val waitMs = nativeBridge?.acquireWaitMs(host, now)
            ?: acquireFallbackWaitMs(host, now)

        if (waitMs in 1..MAX_PACING_SLEEP_MS) {
            try {
                TimeUnit.MILLISECONDS.sleep(waitMs)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }

        val response = chain.proceed(request)
        val isCfChallenge = response.header("cf-mitigated") == "challenge"
        val retryAfterMs = response.header("Retry-After")
            ?.trim()
            ?.toLongOrNull()
            ?.times(1000L)
            ?.coerceIn(0L, MAX_BACKOFF_MS)

        val doneNow = System.currentTimeMillis()
        val bridge = nativeBridge
        if (bridge != null) {
            bridge.reportOutcome(host, response.code, isCfChallenge, retryAfterMs, doneNow)
        } else {
            reportFallbackOutcome(host, response.code, isCfChallenge, retryAfterMs, doneNow)
        }

        return response
    }

    private fun acquireFallbackWaitMs(host: String, nowMs: Long): Long {
        val state = fallbackHosts.computeIfAbsent(host) { HostState() }
        synchronized(state) {
            val wait = (state.nextAllowedMs - nowMs).coerceAtLeast(0L)
            val slot = maxOf(nowMs, state.nextAllowedMs)
            state.nextAllowedMs = slot + state.intervalMs
            return wait
        }
    }

    private fun reportFallbackOutcome(
        host: String,
        statusCode: Int,
        isCfChallenge: Boolean,
        retryAfterMs: Long?,
        nowMs: Long,
    ) {
        val state = fallbackHosts.computeIfAbsent(host) { HostState() }
        synchronized(state) {
            if (isCfChallenge || statusCode == 429 || statusCode == 503) {
                state.cleanStreak = 0
                val backedOff = ((maxOf(state.intervalMs, 250L) * 5L) / 2L).coerceAtMost(15_000L)
                state.intervalMs = backedOff
                state.nextAllowedMs = nowMs + (retryAfterMs ?: backedOff).coerceAtMost(MAX_BACKOFF_MS)
            } else if (statusCode in 200..399) {
                state.cleanStreak++
                if (state.cleanStreak >= 3) {
                    state.intervalMs = (state.intervalMs - 40L).coerceAtLeast(40L)
                    state.cleanStreak = 0
                }
            }
        }
    }

    companion object {
        private const val MAX_PACING_SLEEP_MS = 8_000L
        private const val MAX_BACKOFF_MS = 30_000L

        @Volatile
        var nativeBridge: AimdBridge? = null
    }
}
