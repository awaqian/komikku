package eu.kanade.tachiyomi.ui.reader.translator

/**
 * Tiny deterministic property-testing harness.
 *
 * The project already ships JUnit Jupiter + Kotest assertions, but no generator library, and adding
 * one just for these reader tests is not worth the dependency. Every generator here is seeded, so a
 * failure prints a seed that reproduces it exactly.
 */
internal class SeededRandom(seed: Long) {
    private var state: Long = seed * MULTIPLIER + INCREMENT

    fun nextLong(): Long {
        state = state * MULTIPLIER + INCREMENT
        return state
    }

    /** Non-negative int below [bound]. */
    fun nextInt(bound: Int): Int {
        require(bound > 0) { "bound must be positive, was $bound" }
        return ((nextLong() ushr 33).toInt()) % bound
    }

    /** Value in `0.0..<1.0`. */
    fun nextDouble(): Double = (nextLong() ushr 11).toDouble() / TWO_POW_53

    fun nextFloatIn(min: Float, max: Float): Float = min + (max - min) * nextDouble().toFloat()

    fun nextBoolean(): Boolean = nextLong() and 1L == 0L

    fun <T> pick(items: List<T>): T = items[nextInt(items.size)]

    private companion object {
        const val MULTIPLIER = 6364136223846793005L
        const val INCREMENT = 1442695040888963407L
        const val TWO_POW_53 = 9007199254740992.0
    }
}

/**
 * Run [check] [iterations] times, wrapping a failure with the iteration and seed that produced it.
 */
internal fun forAll(
    iterations: Int = 2_000,
    seed: Long = 0x5EED_1234_ABCD_0001L,
    check: (SeededRandom) -> Unit,
) {
    val random = SeededRandom(seed)
    repeat(iterations) { iteration ->
        try {
            check(random)
        } catch (e: AssertionError) {
            throw AssertionError("property failed at iteration $iteration, seed=0x${seed.toString(16)}", e)
        }
    }
}
