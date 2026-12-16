// KMK -->
// Host JVM bench: Rust sync batch (UniFFI+JNA) vs old Kotlin logic.
// Run: see BATCH-REPORT-sync.md.
import eu.kanade.tachiyomi.core.rust.uniffi.SyncAnilistUpdate
import eu.kanade.tachiyomi.core.rust.uniffi.SyncChapterKey
import eu.kanade.tachiyomi.core.rust.uniffi.SyncChapterPair
import eu.kanade.tachiyomi.core.rust.uniffi.SyncEnqueueInput
import eu.kanade.tachiyomi.core.rust.uniffi.SyncMalUpdate
import eu.kanade.tachiyomi.core.rust.uniffi.SyncQueueCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.SyncLibraryEnqueueInput
import eu.kanade.tachiyomi.core.rust.uniffi.SyncLibraryManga
import eu.kanade.tachiyomi.core.rust.uniffi.SyncQueuedEntry
import eu.kanade.tachiyomi.core.rust.uniffi.syncAnilistUpdateVarsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncChapterDiffBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncChapterMergeBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncMalUpdateFormBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncPlanEnqueueBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncPlanEnqueueLibrary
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

private fun report(name: String, kotlinNs: Long, rustNs: Long, extra: String = "") {
    val ratio = kotlinNs.toDouble() / rustNs
    val verdict = if (ratio >= 1) "%.2fx FASTER".format(ratio) else "%.2fx SLOWER".format(1 / ratio)
    println("%-46s | Kotlin: %10d ns | Rust(UniFFI): %10d ns | %s %s".format(name, kotlinNs, rustNs, verdict, extra))
}

// ---- old Kotlin logic (Downloader.queueChapters pure part, no disk probe) ----
private data class Cand(val id: Long, val order: Long, val downloaded: Boolean)
private data class Queued(val id: Long, val source: Long, val unmetered: Boolean)

private fun kotlinPlan(cands: List<Cand>, queued: List<Queued>, newSource: Long): Pair<List<Long>, Boolean> {
    val ids = cands.asSequence()
        .filter { !it.downloaded }
        .sortedByDescending { it.order }
        .filter { c -> queued.none { it.id == c.id } }
        .map { it.id }
        .toList()
    val queuedDownloads = queued.count { !it.unmetered } + ids.size
    val maxFromSource = (queued.filter { !it.unmetered }.groupBy { it.source }.mapValues { it.value.size } +
        mapOf(newSource to ((queued.count { it.source == newSource && !it.unmetered }) + ids.size)))
        .maxOfOrNull { it.value } ?: 0
    return ids to (queuedDownloads > 30 || maxFromSource > 15)
}

// ---- old Kotlin logic (SyncService.mergeChapters, no logging) ----
private data class Ch(val url: String, val version: Long, var sourceOrder: Long)

private fun kotlinMerge(local: List<Ch>, remote: List<Ch>): List<Ch> {
    val localMap = local.associateBy { it.url }
    val remoteMap = remote.associateBy { it.url }
    return (localMap.keys + remoteMap.keys).distinct().mapNotNull { key ->
        val l = localMap[key]
        val r = remoteMap[key]
        when {
            l != null && r == null -> l
            l == null && r != null -> r
            l != null && r != null -> if (l.version >= r.version) {
                if (local.size < remote.size) l.copy(sourceOrder = r.sourceOrder) else l
            } else {
                r
            }
            else -> null
        }
    }
}

fun main() {
    println("=== Sync Batch: Rust (UniFFI + JNA) vs Kotlin/JVM ===")

    // Download plan: whole library, M manga x 100 candidates, queue 200.
    for (mangaCount in listOf(1, 10, 100)) {
        val queued = (0 until 200).map { Queued(it.toLong(), (it % 5).toLong(), false) }
        val kotlinInputs = (0 until mangaCount).map { m ->
            (0 until 100).map { i ->
                Cand(1000L * m + i, (100 - i).toLong(), i % 5 == 0)
            }
        }
        val rustInputs = kotlinInputs.map { cands ->
            SyncEnqueueInput(
                candidates = cands.map { SyncQueueCandidate(it.id, it.order, it.downloaded) },
                queued = queued.map { SyncQueuedEntry(it.id, it.source, it.unmetered) },
                newSourceId = 7L,
                newSourceUnmetered = false,
                warnQueuedThreshold = 30L,
                warnPerSourceThreshold = 15L,
            )
        }
        val libraryInput = SyncLibraryEnqueueInput(
            queued = queued.map { SyncQueuedEntry(it.id, it.source, it.unmetered) },
            warnQueuedThreshold = 30L,
            warnPerSourceThreshold = 15L,
            manga = kotlinInputs.map { cands ->
                SyncLibraryManga(
                    candidates = cands.map { SyncQueueCandidate(it.id, it.order, it.downloaded) },
                    newSourceId = 7L,
                    newSourceUnmetered = false,
                )
            },
        )
        val kotlinResult = kotlinInputs.map { kotlinPlan(it, queued, 7L).first }
        val rustResult = syncPlanEnqueueLibrary(libraryInput).map { it.ids }
        check(rustResult == syncPlanEnqueueBatch(rustInputs).map { it.ids }) { "library==batch parity" }
        check(kotlinResult == rustResult) { "download plan parity failed at $mangaCount manga" }
        val iters = if (mangaCount >= 100) 20 else 200
        val kotlinNs = measureMedianNs(20, 9, iters) { kotlinInputs.map { kotlinPlan(it, queued, 7L) } }
        val rustNs = measureMedianNs(20, 9, iters) { syncPlanEnqueueLibrary(libraryInput) }
        val perItemNs = measureMedianNs(20, 9, iters) { rustInputs.map { syncPlanEnqueueBatch(listOf(it)) } }
        report(
            "download plan batch (${mangaCount} manga x100)",
            kotlinNs,
            rustNs,
            "(per-item UniFFI: $perItemNs ns)",
        )
    }

    // Chapter diff/merge: whole library, M manga x 100 chapters, 10% newer remote.
    for (mangaCount in listOf(1, 10, 100)) {
        val kotlinPairs = (0 until mangaCount).map { m ->
            val local = (0 until 100).map { Ch("/m$m/c$it", 1L, it.toLong()) }
            val remote = (0 until 100).map { Ch("/m$m/c$it", if (it % 10 == 0) 2L else 1L, it.toLong()) }
            local to remote
        }
        val rustPairs = kotlinPairs.map { (local, remote) ->
            SyncChapterPair(
                local = local.map { SyncChapterKey(it.url, it.version, it.sourceOrder) },
                remote = remote.map { SyncChapterKey(it.url, it.version, it.sourceOrder) },
            )
        }
        val kotlinMerged = kotlinPairs.map { (l, r) -> kotlinMerge(l, r).map { it.url to it.version } }
        val rustOutcomes = syncChapterDiffBatch(rustPairs)
        check(
            syncChapterMergeBatch(rustPairs) == rustOutcomes.map { it.merged },
        ) { "merge-only parity failed" }
        val rustMerged = rustOutcomes.map { outcome ->
            outcome.merged.map { ref ->
                val version = if (ref.localWon) 1L else 2L
                ref.url to version
            }
        }
        check(kotlinMerged == rustMerged) { "chapter merge parity failed at $mangaCount manga" }
        check(rustOutcomes.all { it.differ && it.updated.size == 10 }) { "diff parity failed" }
        val iters = if (mangaCount >= 100) 20 else 200
        val kotlinNs = measureMedianNs(20, 9, iters) { kotlinPairs.map { (l, r) -> kotlinMerge(l, r) } }
        val rustNs = measureMedianNs(20, 9, iters) { syncChapterMergeBatch(rustPairs) }
        val perItemNs = measureMedianNs(20, 9, iters) { rustPairs.map { syncChapterDiffBatch(listOf(it)) } }
        report(
            "chapter merge batch (${mangaCount} manga x100)",
            kotlinNs,
            rustNs,
            "(per-item UniFFI: $perItemNs ns)",
        )
    }

    // Tracker payloads: 1000 tracks at once.
    val anilist = (0 until 1000).map {
        SyncAnilistUpdate(it.toLong(), (it % 500).toLong(), "CURRENT", 80L, false)
    }
    val kotlinAnilist = {
        anilist.map {
            "{\"listId\":${it.listId},\"progress\":${it.progress},\"status\":\"${it.status}\"," +
                "\"score\":${it.score},\"private\":${it.private}," +
                "\"startedAt\":{\"year\":null,\"month\":null,\"day\":null}," +
                "\"completedAt\":{\"year\":null,\"month\":null,\"day\":null}}"
        }
    }
    check(kotlinAnilist() == syncAnilistUpdateVarsBatch(anilist)) { "anilist parity failed" }
    report(
        "anilist vars batch (1000 tracks)",
        measureMedianNs(20, 9, 200) { kotlinAnilist() },
        measureMedianNs(20, 9, 200) { syncAnilistUpdateVarsBatch(anilist) },
    )

    val mal = (0 until 1000).map {
        SyncMalUpdate("reading", false, 8.0, (it % 500).toDouble(), "2026-01-01", null)
    }
    val kotlinMal = {
        mal.map {
            listOf(
                "status" to it.status,
                "is_rereading" to it.isRereading.toString(),
                "score" to it.score.toString(),
                "num_chapters_read" to it.lastChapterRead.toInt().toString(),
                "start_date" to it.startDate!!,
            )
        }
    }
    val rustMal = syncMalUpdateFormBatch(mal).map { pairs -> pairs.map { it.name to it.value } }
    check(kotlinMal() == rustMal) { "mal parity failed" }
    report(
        "mal form batch (1000 tracks)",
        measureMedianNs(20, 9, 200) { kotlinMal() },
        measureMedianNs(20, 9, 200) { syncMalUpdateFormBatch(mal) },
    )

    println("ALL PARITY ASSERTIONS PASSED.")
}
// KMK <--
