// Host JVM only. Compile against the generated UniFFI binding and run with
// `-Djna.library.path=<dir holding libkomikku_rust_core.so>`; see
// `benches/run-search-batch-bench.sh`.
//
// Measures the search batch bridge over real JNA -> UniFFI -> Rust calls against
// the Kotlin code the batch replaces in production:
//   * `RecommendationSearchHelper` ranking  -> `rankRecommendationUrlsMulti`
//   * `BaseSmartSearchEngine` title scoring -> `scoreTitleSimilaritiesMulti`
// The batch form (one bridge crossing for a whole list) and the per-item form
// (one crossing per element) are both measured, so the bridge overhead the batch
// amortizes is visible instead of assumed.
import eu.kanade.tachiyomi.core.rust.uniffi.SmartSearchQuery
import eu.kanade.tachiyomi.core.rust.uniffi.rankRecommendationUrls
import eu.kanade.tachiyomi.core.rust.uniffi.rankRecommendationUrlsMulti
import eu.kanade.tachiyomi.core.rust.uniffi.scoreTitleSimilarities
import eu.kanade.tachiyomi.core.rust.uniffi.scoreTitleSimilaritiesMulti
import java.util.Locale
import kotlin.system.measureNanoTime

private const val WARMUP = 200
private const val SAMPLES = 31
private const val OPS = 10
private const val SOURCES = 5
private const val QUERIES = 5

@Volatile
private var sink: Any? = null

/** Kotlin's old `RecommendationSearchHelper` ranking, kept verbatim. */
private fun kotlinRank(urls: List<String>): List<Pair<String, Int>> = urls
    .groupingBy { it }
    .eachCount()
    .entries
    .sortedByDescending { it.value }
    .map { it.key to it.value }

/**
 * Kotlin's `NormalizedLevenshtein.similarity` semantics (`com.aallam.similarity`,
 * a commons-text port): UTF-16 code units, case sensitive, `1 - distance / max(len)`.
 */
private fun kotlinSimilarity(left: String, right: String): Double {
    if (left.isEmpty() && right.isEmpty()) return 1.0
    var previous = IntArray(right.length + 1) { it }
    var current = IntArray(right.length + 1)
    for (i in 1..left.length) {
        current[0] = i
        for (j in 1..right.length) {
            val substitution = if (left[i - 1] == right[j - 1]) 0 else 1
            current[j] = minOf(previous[j] + 1, current[j - 1] + 1, previous[j - 1] + substitution)
        }
        val swap = previous
        previous = current
        current = swap
    }
    val longest = maxOf(left.length, right.length)
    return 1.0 - previous[right.length].toDouble() / longest.toDouble()
}

private fun measure(label: String, block: () -> Any) {
    repeat(WARMUP) { sink = block() }
    val samples = List(SAMPLES) {
        measureNanoTime { repeat(OPS) { sink = block() } } / OPS
    }.sorted()
    // The host is shared with other build jobs, so both the median and the least
    // contended sample (`min`) are printed; comparisons use `min`.
    println(
        String.format(
            Locale.ROOT,
            "%-26s %12d %12d ns/op",
            label,
            samples[SAMPLES / 2],
            samples.first(),
        ),
    )
}

private fun urlGroup(size: Int, seed: Int): List<String> = List(size) {
    "https://example.org/source$seed/manga/${(it + seed) % maxOf(1, size / 4)}"
}

private fun titles(size: Int): List<String> = List(size) {
    "Dungeon Meshi - Vol. $it ${if (it % 3 == 0) "…" else ""} (${it % 7})"
}

private fun check(condition: Boolean, message: String) {
    if (!condition) throw AssertionError(message)
}

/**
 * Parity gate before timing: the batch bridge must agree with the per-item bridge
 * and with the Kotlin code it replaces, otherwise the numbers are meaningless.
 */
private fun verify(size: Int) {
    val groups = List(SOURCES) { urlGroup(size, it) }
    val batchUrls = rankRecommendationUrlsMulti(groups)
    val perGroupUrls = groups.map { rankRecommendationUrls(it) }
    check(batchUrls == perGroupUrls, "url batch != per-group at size=$size")
    groups.forEachIndexed { index, urls ->
        val kotlin = kotlinRank(urls)
        check(
            kotlin == batchUrls[index].map { it.url to it.count.toInt() },
            "url batch != Kotlin at size=$size group=$index",
        )
    }

    val candidates = titles(size)
    val queries = List(QUERIES) { "dungeon meshi vol $it" }
    val batchScores = scoreTitleSimilaritiesMulti(queries.map { SmartSearchQuery(it, candidates) })
    queries.forEachIndexed { index, query ->
        val perItem = candidates.map { scoreTitleSimilarities(query, listOf(it)).single() }
        val kotlin = candidates.map { kotlinSimilarity(query, it) }
        check(batchScores[index] == perItem, "score batch != per-item at size=$size query=$index")
        check(batchScores[index] == kotlin, "score batch != Kotlin at size=$size query=$index")
    }
    println("parity ok at size=$size")
}

fun main(args: Array<String>) {
    val sizes = args.mapNotNull { it.toIntOrNull() }.ifEmpty { listOf(100, 1000) }
    sizes.forEach { verify(it) }

    for (size in sizes) {
        println("--- size=$size ($SOURCES sources, $QUERIES queries) median min ---")
        val groups = List(SOURCES) { urlGroup(size, it) }
        val batchUrlInput = List(SOURCES) { urlGroup(size, it) }
        val candidates = titles(size)
        val batchQueries = List(QUERIES) { "dungeon meshi vol $it" }
        val batchScoreInput = batchQueries.map { SmartSearchQuery(it, candidates) }
        val singleScoreInput = listOf(SmartSearchQuery(batchQueries[0], candidates))
        val query = batchQueries[0]

        measure("urls-rust-batch") { rankRecommendationUrlsMulti(batchUrlInput) }
        measure("urls-rust-per-group") { groups.map { rankRecommendationUrls(it) } }
        // Same element count as `urls-rust-batch`, but one flat list: isolates the cost of
        // the buffer size from the cost of the nesting.
        measure("urls-rust-flat") { rankRecommendationUrls(batchUrlInput.flatten()) }
        measure("urls-kotlin") { groups.map { kotlinRank(it) } }

        measure("score-rust-batch-5q") { scoreTitleSimilaritiesMulti(batchScoreInput) }
        measure("score-rust-batch-1q") { scoreTitleSimilaritiesMulti(singleScoreInput) }
        measure("score-rust-per-item") { candidates.map { scoreTitleSimilarities(query, listOf(it)) } }
        measure("score-kotlin-5q") { batchQueries.map { q -> candidates.map { kotlinSimilarity(q, it) } } }
        measure("score-kotlin") { candidates.map { kotlinSimilarity(query, it) } }

        // Fixed cost of one bridge crossing, payload-free.
        measure("bridge-noop-url") { rankRecommendationUrls(emptyList()) }
        measure("bridge-noop-score") { scoreTitleSimilarities("", emptyList()) }
    }
}
