package eu.kanade.tachiyomi.ui.reader.translator

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import kotlin.random.Random

/**
 * Invariants of the retry schedule: bounded attempts, growing delay, hard ceiling.
 *
 * Without a bound a rejected API key would be retried forever and every page would sit in the queue
 * burning quota, so the schedule is pinned here rather than only on a device.
 */
class RetryBackoffPropertyTest {

    private fun baseDelayMs(attempt: Int): Long = 600L * (1L shl attempt.coerceAtMost(4))

    @Test
    fun `delay never exceeds the ceiling`() {
        forAll { random ->
            repeat(16) { attempt ->
                val delay = RetryBackoff.delayMs(attempt, Random(random.nextLong()))
                assertTrue(delay <= RetryBackoff.MAX_DELAY_MS, "attempt $attempt waited $delay ms")
                assertTrue(delay > 0L, "attempt $attempt waited a non-positive time")
            }
        }
    }

    @Test
    fun `delay never shrinks as attempts pile up`() {
        forAll { random ->
            val seed = random.nextLong()
            val delays = (0..8).map { RetryBackoff.delayMs(it, Random(seed + it)) }
            delays.zipWithNext { first, second ->
                assertTrue(second >= first, "delay went backwards: $first then $second")
            }
        }
    }

    @Test
    fun `delay grows exponentially until it hits the ceiling`() {
        val random = Random(7)
        (0..3).forEach { attempt ->
            val delay = RetryBackoff.delayMs(attempt, random)
            assertTrue(delay >= baseDelayMs(attempt), "attempt $attempt was shorter than its base")
            assertTrue(delay < baseDelayMs(attempt) + 250L, "attempt $attempt carried too much jitter")
        }
        assertEquals(RetryBackoff.MAX_DELAY_MS, RetryBackoff.delayMs(8, Random(7)))
    }

    @Test
    fun `a negative attempt is treated as the first one`() {
        forAll { random ->
            val seed = random.nextLong()
            val first = RetryBackoff.delayMs(0, Random(seed))
            assertEquals(first, RetryBackoff.delayMs(-1, Random(seed)))
            assertTrue(RetryBackoff.delayMs(-5, Random(seed)) > 0L)
        }
    }

    @Test
    fun `the retry loop is bounded`() {
        assertEquals(3, RetryBackoff.MAX_ATTEMPTS)
        val attempts = (0 until RetryBackoff.MAX_ATTEMPTS).toList()
        assertEquals(3, attempts.size)
        assertTrue(attempts.last() == RetryBackoff.MAX_ATTEMPTS - 1)
    }
}
