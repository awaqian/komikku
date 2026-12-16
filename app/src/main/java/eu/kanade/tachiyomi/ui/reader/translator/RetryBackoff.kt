package eu.kanade.tachiyomi.ui.reader.translator

import kotlin.random.Random

/**
 * Retry schedule for a single chat-completion call.
 *
 * Extracted from [OpenAiCompatibleTranslator] so the bounds can be checked on the JVM: the delay must
 * grow with the attempt, must never exceed [MAX_DELAY_MS], and the loop must stop after
 * [MAX_ATTEMPTS] calls instead of retrying a rejected API key forever.
 */
internal object RetryBackoff {

    /** Total calls per request, including the first one. */
    const val MAX_ATTEMPTS = 3

    /** Ceiling for a single sleep, so a long outage still surfaces an error quickly. */
    const val MAX_DELAY_MS = 8_000L

    private const val BASE_MS = 600L
    private const val JITTER_BOUND_MS = 250L
    private const val MAX_SHIFT = 4

    /** Delay before retrying after a failed [attempt] (0-based), with [random] jitter applied. */
    fun delayMs(attempt: Int, random: Random): Long {
        val base = BASE_MS * (1L shl attempt.coerceIn(0, MAX_SHIFT))
        val jitter = random.nextLong(0L, JITTER_BOUND_MS)
        return (base + jitter).coerceAtMost(MAX_DELAY_MS)
    }
}
