// KMK -->
// Host JVM bench: Rust dedup batch (UniFFI+JNA) vs old Kotlin logic.
// Run like run-search-batch-bench.sh with this file (see RUSTWAVE-REPORT-dedup.md).
import eu.kanade.tachiyomi.core.rust.uniffi.DedupMangaEntry
import eu.kanade.tachiyomi.core.rust.uniffi.dedupDetectNewChaptersBatch
import eu.kanade.tachiyomi.core.rust.uniffi.dedupDuplicateMangaGroupsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.dedupKeepIndicesBatch
import kotlin.system.measureNanoTime

@Volatile
private var blackhole: Any? = null

private fun measureMedianNs(warmup: Int, samples: Int, iters: Int, block: () -> Any?): Long {
    val start = System.nanoTime()
    var warmed = 0
    while (warmed < warmup || System.nanoTime() - start < 300_000_000L) {
        blackhole = block()
        warmed++
    }
    val results = LongArray(samples)
    for (s in 0 until samples) {
        results[s] = measureNanoTime { repeat(iters) { blackhole = block() } } / iters
    }
    results.sort()
    return results[samples / 2]
}

private fun report(name: String, kotlinNs: Long, rustNs: Long) {
    val ratio = kotlinNs.toDouble() / rustNs
    val verdict = if (ratio >= 1) "%.2fx FASTER".format(ratio) else "%.2fx SLOWER".format(1 / ratio)
    println("%-46s | Kotlin: %10d ns | Rust(UniFFI): %10d ns | %s".format(name, kotlinNs, rustNs, verdict))
}

// Old Kotlin: SyncChaptersWithSource removed/new detection, O(source x db).
private fun kotlinDetect(source: List<String>, db: List<String>): Pair<List<Int>, List<Int>> {
    val removed = db.indices.filter { i -> source.none { it == db[i] } }
    val newIdx = source.indices.filter { i -> db.none { it == source[i] } }
    return newIdx to removed
}

fun main() {
    println("=== Dedup Batch: Rust (UniFFI + JNA) vs Kotlin/JVM ===")
    for (n in listOf(100, 1000, 5000)) {
        // db = chapters 0..n, source = chapters n/10..n + 10% new on top.
        val db = (0 until n).map { "/manga/chapter-$it" }
        val source = (n / 10 until n).map { "/manga/chapter-$it" } +
            (0 until n / 10).map { "/manga/new-$it" }
        val kotlin = kotlinDetect(source, db)
        val rust = dedupDetectNewChaptersBatch(source, db)
        check(rust.newIndices.map { it.toInt() } == kotlin.first) { "new parity n=$n" }
        check(rust.removedDbIndices.map { it.toInt() } == kotlin.second) { "removed parity n=$n" }
        val iters = if (n >= 5000) 20 else 200
        report(
            "detect new/removed n=$n",
            measureMedianNs(5, 9, iters) { kotlinDetect(source, db) },
            measureMedianNs(5, 9, iters) { dedupDetectNewChaptersBatch(source, db) },
        )

        val withDups = source + source.take(n / 10)
        check(
            dedupKeepIndicesBatch(withDups).map { withDups[it.toInt()] } ==
                withDups.distinctBy { it },
        ) { "keep parity n=$n" }
        report(
            "distinctBy url n=${withDups.size}",
            measureMedianNs(5, 9, iters) { withDups.distinctBy { it } },
            measureMedianNs(5, 9, iters) { dedupKeepIndicesBatch(withDups) },
        )
    }
    for (n in listOf(1000, 10000)) {
        val entries = (0 until n).map { DedupMangaEntry(it.toLong(), "Title ${it % (n / 2)}") }
        val kotlinGroups = entries.indices
            .groupBy { entries[it].title.lowercase() }
            .values.filter { it.size >= 2 }
        val rustGroups = dedupDuplicateMangaGroupsBatch(entries)
        check(rustGroups.size == kotlinGroups.size) { "manga groups parity n=$n" }
        report(
            "duplicate manga groups n=$n",
            measureMedianNs(5, 9, 50) {
                entries.indices.groupBy { entries[it].title.lowercase() }.values.filter { it.size >= 2 }
            },
            measureMedianNs(5, 9, 50) { dedupDuplicateMangaGroupsBatch(entries) },
        )
    }
}
// KMK <--
