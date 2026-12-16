package eu.kanade.tachiyomi.ui.reader.translator

/**
 * Poll schedule used by [ChapterTranslationManager] while it waits for a page image to become
 * readable.
 *
 * Extracted from the worker loop so the schedule can be checked on the JVM: the loop itself needs a
 * live [eu.kanade.tachiyomi.ui.reader.model.ReaderPage] and the Rust queue, but the timing rule is
 * pure arithmetic.
 */
internal object PageWaitPolling {

    /** Total time a page image may take to become readable before the page is reported as failed. */
    const val TIMEOUT_MS = 6_000L

    /** First poll interval. Small enough that a page already in the cache is picked up immediately. */
    const val INITIAL_DELAY_MS = 20L

    /** Upper bound for the poll interval, so a stalled page does not spin. */
    const val MAX_DELAY_MS = 250L

    /** Next poll interval: doubles until it reaches [MAX_DELAY_MS], then stays there. */
    fun nextDelay(currentMs: Long): Long = (currentMs * 2).coerceAtMost(MAX_DELAY_MS)

    /**
     * Total wall-clock time a stalled page accumulates before [TIMEOUT_MS] is reached, following
     * [nextDelay]. Used by tests to pin the schedule's budget; the worker loop uses a monotonic
     * deadline instead of summing, so a delayed coroutine cannot stretch the budget.
     */
    fun scheduleBudgetMs(): Long {
        var elapsed = 0L
        var delay = INITIAL_DELAY_MS
        while (elapsed < TIMEOUT_MS) {
            elapsed += delay
            delay = nextDelay(delay)
        }
        return elapsed
    }
}
