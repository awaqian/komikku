package eu.kanade.tachiyomi.ui.reader.translator

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Invariants of the page-image wait loop in [ChapterTranslationManager].
 *
 * The loop used to sleep a fixed 250 ms, so a page whose image landed 5 ms after the check still waited
 * the full interval before translation started. The schedule now starts at [PageWaitPolling.INITIAL_DELAY_MS]
 * and backs off, while the total budget stays [PageWaitPolling.TIMEOUT_MS].
 */
class PageWaitPollingPropertyTest {

    @Test
    fun `schedule starts small and backs off`() {
        assertEquals(40L, PageWaitPolling.nextDelay(PageWaitPolling.INITIAL_DELAY_MS))
        assertEquals(80L, PageWaitPolling.nextDelay(40L))
        assertEquals(160L, PageWaitPolling.nextDelay(80L))
        assertEquals(250L, PageWaitPolling.nextDelay(160L))
    }

    @Test
    fun `schedule never shrinks and never exceeds the ceiling`() {
        var delay = PageWaitPolling.INITIAL_DELAY_MS
        repeat(64) {
            val next = PageWaitPolling.nextDelay(delay)
            assertTrue(next > 0L, "delay must stay positive, was $next")
            assertTrue(next >= delay, "delay shrank from $delay to $next")
            assertTrue(next <= PageWaitPolling.MAX_DELAY_MS, "delay $next exceeds the ceiling")
            delay = next
        }
        assertEquals(PageWaitPolling.MAX_DELAY_MS, delay)
    }

    @Test
    fun `a stalled page still gives up inside the budget`() {
        val budget = PageWaitPolling.scheduleBudgetMs()
        assertTrue(budget >= PageWaitPolling.TIMEOUT_MS, "budget $budget ends before the timeout")
        assertTrue(
            budget <= PageWaitPolling.TIMEOUT_MS + PageWaitPolling.MAX_DELAY_MS,
            "budget $budget overshoots by more than one poll",
        )
    }

    @Test
    fun `a stalled page costs a bounded number of polls`() {
        var elapsed = 0L
        var delay = PageWaitPolling.INITIAL_DELAY_MS
        var polls = 0
        while (elapsed < PageWaitPolling.TIMEOUT_MS) {
            elapsed += delay
            delay = PageWaitPolling.nextDelay(delay)
            polls++
        }
        // 27 with the current constants; the bound keeps a future tweak from turning this into a spin.
        assertTrue(polls <= 32, "wait loop polls $polls times")
    }

    @Test
    fun `a page that is ready immediately waits at most one short poll`() {
        assertTrue(PageWaitPolling.INITIAL_DELAY_MS <= 25L)
        assertTrue(PageWaitPolling.MAX_DELAY_MS * 24 <= PageWaitPolling.TIMEOUT_MS)
    }
}
