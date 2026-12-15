// KMK -->
// Host JVM bench: Rust mass-download plan (UniFFI+JNA, one call for the whole
// library) vs the old Kotlin queueChapters planning repeated per manga.
// Compile against the generated binding + jna.jar, run with
// -Djna.library.path=rust-core/target/release. See RUSTWAVE-REPORT-download.md.
import eu.kanade.tachiyomi.core.rust.uniffi.DownloadMassCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.DownloadMassInput
import eu.kanade.tachiyomi.core.rust.uniffi.DownloadMassQueued
import eu.kanade.tachiyomi.core.rust.uniffi.downloadPlanMassBatch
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

private data class Cand(
    val id: Long,
    val manga: Long,
    val source: Long,
    val order: Long,
    val downloaded: Boolean,
)

// Old Kotlin logic (Downloader.queueChapters pure part, no disk probe),
// repeated once per manga like a whole-library "download all" would.
private fun kotlinPlanLibrary(
    manga: List<List<Cand>>,
    queuedIds: List<Long>,
): List<Long> {
    val out = mutableListOf<Long>()
    for (chapters in manga) {
        out += chapters.asSequence()
            .filter { !it.downloaded }
            .sortedByDescending { it.order }
            .filter { c -> queuedIds.none { it == c.id } }
            .map { it.id }
            .toList()
    }
    return out
}

fun main() {
    for ((mangaCount, perManga) in listOf(1 to 100, 10 to 100, 100 to 100, 100 to 1000)) {
        val manga = (0 until mangaCount).map { m ->
            (0 until perManga).map { i ->
                Cand(
                    id = (m * perManga + i).toLong(),
                    manga = m.toLong(),
                    source = (m % 5).toLong(),
                    order = i.toLong(),
                    downloaded = i % 7 == 0,
                )
            }
        }
        val queued = (0 until 50).map { DownloadMassQueued(it * 13L, (it % 5).toLong(), false) }
        val queuedIds = queued.map { it.chapterId }
        val input = DownloadMassInput(
            candidates = manga.flatten().map {
                DownloadMassCandidate(
                    chapterId = it.id,
                    mangaId = it.manga,
                    sourceId = it.source,
                    sourceOrder = it.order,
                    priority = 0,
                    downloaded = it.downloaded,
                    unmetered = false,
                    estBytes = 5_000_000,
                    estPages = 20,
                )
            },
            queued = queued,
            warnQueuedThreshold = 30,
            warnPerSourceThreshold = 15,
        )
        val kotlinIds = kotlinPlanLibrary(manga, queuedIds).toSet()
        val rustPlan = downloadPlanMassBatch(input)
        check(rustPlan.ids.toSet() == kotlinIds) { "parity failed at $mangaCount x $perManga" }

        val iters = if (mangaCount * perManga >= 10_000) 20 else 200
        val kotlinNs = measureMedianNs(50, 9, iters) { kotlinPlanLibrary(manga, queuedIds) }
        val rustNs = measureMedianNs(50, 9, iters) { downloadPlanMassBatch(input) }
        val ratio = kotlinNs.toDouble() / rustNs
        val verdict = if (ratio >= 1) "%.2fx FASTER".format(ratio) else "%.2fx SLOWER".format(1 / ratio)
        println(
            "mass plan %3d manga x %4d ch | Kotlin: %10d ns | Rust(UniFFI): %10d ns | %s"
                .format(mangaCount, perManga, kotlinNs, rustNs, verdict),
        )
    }
}
// KMK <--
