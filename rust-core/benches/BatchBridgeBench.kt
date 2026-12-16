import eu.kanade.tachiyomi.core.rust.RustChapterProgress
import eu.kanade.tachiyomi.core.rust.RustCoreBridge as Core
import eu.kanade.tachiyomi.core.rust.RustJobOutcome
import eu.kanade.tachiyomi.core.rust.RustPageKey
import eu.kanade.tachiyomi.core.rust.RustPageKeyRequest
import eu.kanade.tachiyomi.core.rust.RustTranslationJob
import java.security.MessageDigest
import kotlin.system.measureNanoTime

// Host JVM bench for the BATCH wave: batch UniFFI crossings (including the
// bridge overhead) vs the legacy per-item Kotlin path and the old per-item
// Rust crossings. Compile against the real facade + generated binding.

private val HEX_CHARS = "0123456789abcdef".toCharArray()

private fun sha256Hex(bytes: ByteArray): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
    val sb = StringBuilder(digest.size * 2)
    for (b in digest) {
        val v = b.toInt() and 0xFF
        sb.append(HEX_CHARS[v ushr 4])
        sb.append(HEX_CHARS[v and 0x0F])
    }
    return sb.toString()
}

// Copy of the pre-RUST50 pure-Kotlin fallback in RustCoreBridge.kt (private there).
private fun legacyCacheKey(pageHash: String, targetLang: String, modelId: String, promptVersion: Int): String {
    val payload = "komikku-tr-v1\u0000${pageHash.trim()}\u0000${targetLang.trim().lowercase()}\u0000${modelId.trim()}\u0000$promptVersion"
    return sha256Hex(payload.toByteArray(Charsets.UTF_8))
}

private fun legacyPageKeys(requests: List<RustPageKeyRequest>): List<RustPageKey> =
    requests.map { request ->
        val hash = sha256Hex(request.bytes)
        RustPageKey(
            page_index = request.page_index,
            page_hash = hash,
            cache_key = legacyCacheKey(hash, request.target_lang, request.model_id, request.prompt_version),
        )
    }

private fun singularPageKeys(requests: List<RustPageKeyRequest>): List<RustPageKey> =
    requests.map { request ->
        val hash = Core.hashPageBytes(request.bytes)
        RustPageKey(
            page_index = request.page_index,
            page_hash = hash,
            cache_key = Core.translationCacheKey(
                hash,
                request.target_lang,
                request.model_id,
                request.prompt_version,
            ),
        )
    }

private fun batchPageKeys(requests: List<RustPageKeyRequest>): List<RustPageKey> = Core.pageKeys(requests)

// Copy of RustCoreBridge.FallbackQueue (private there): the old pure-Kotlin queue.
private class LegacyQueue {
    private val pending = ArrayList<RustTranslationJob>()
    private val seenKeys = HashSet<String>()
    private val totals = HashMap<Long, Int>()
    private val completed = HashMap<Long, Int>()
    private val failed = HashMap<Long, Int>()

    fun enqueueChapter(chapterId: Long, jobs: List<RustTranslationJob>): Int {
        var added = 0
        for (job in jobs) {
            val key = "$chapterId:${job.page_index}:${job.cache_key}"
            if (seenKeys.add(key)) {
                pending.add(job)
                added++
            }
        }
        totals[chapterId] = (totals[chapterId] ?: 0) + added
        sort()
        return added
    }

    fun reprioritize(chapterId: Long, currentPage: Int) {
        for (i in pending.indices) {
            val j = pending[i]
            if (j.chapter_id == chapterId) {
                val p = when {
                    j.page_index == currentPage -> 10_000
                    j.page_index > currentPage -> (5_000 - (j.page_index - currentPage) * 10).coerceAtLeast(100)
                    else -> (2_000 - (currentPage - j.page_index) * 10).coerceAtLeast(10)
                }
                pending[i] = j.copy(priority = p)
            }
        }
        sort()
    }

    fun nextJob(): RustTranslationJob? = if (pending.isEmpty()) null else pending.removeAt(0)

    fun markDone(chapterId: Long, success: Boolean) {
        if (success) {
            completed[chapterId] = (completed[chapterId] ?: 0) + 1
        } else {
            failed[chapterId] = (failed[chapterId] ?: 0) + 1
        }
    }

    fun cancelChapter(chapterId: Long) {
        pending.removeAll { it.chapter_id == chapterId }
        seenKeys.removeAll { it.startsWith("$chapterId:") }
        totals.remove(chapterId)
        completed.remove(chapterId)
        failed.remove(chapterId)
    }

    fun progress(chapterId: Long): RustChapterProgress {
        val pendingCount = pending.count { it.chapter_id == chapterId }
        return RustChapterProgress(
            chapter_id = chapterId,
            total = totals[chapterId] ?: 0,
            completed = completed[chapterId] ?: 0,
            failed = failed[chapterId] ?: 0,
            pending = pendingCount,
        )
    }

    private fun sort() {
        pending.sortWith(compareByDescending<RustTranslationJob> { it.priority }.thenBy { it.page_index })
    }
}

private fun jobsFor(chapterId: Long, count: Int): List<RustTranslationJob> =
    List(count) { idx ->
        RustTranslationJob(
            job_id = "tr-$chapterId-$idx",
            chapter_id = chapterId,
            page_index = idx,
            cache_key = "ja:model:on-device-ltr",
            priority = if (idx == 0) 10_000 else 100,
        )
    }

private fun legacyQueueRound(queue: LegacyQueue, chapterId: Long, count: Int) {
    var job = queue.nextJob()
    var processed = 0
    while (job != null) {
        queue.markDone(chapterId, success = true)
        queue.progress(chapterId)
        processed++
        job = queue.nextJob()
    }
    check(processed == count) { "legacy queue processed $processed of $count" }
}

private fun singularQueueRound(chapterId: Long, count: Int) {
    var job = Core.nextJob()
    var processed = 0
    while (job != null) {
        Core.markDone(chapterId, job.job_id, success = true)
        Core.progress(chapterId)
        processed++
        job = Core.nextJob()
    }
    check(processed == count) { "singular queue processed $processed of $count" }
}

private fun batchQueueRound(chapterId: Long, count: Int) {
    var processed = 0
    var tick = Core.tickQueue(done = emptyList(), nextLimit = 1, progressChapters = listOf(chapterId))
    while (true) {
        val job = tick.jobs.firstOrNull() ?: break
        processed++
        tick = Core.tickQueue(
            done = listOf(RustJobOutcome(chapterId, job.job_id, success = true)),
            nextLimit = 1,
            progressChapters = listOf(chapterId),
        )
    }
    check(processed == count) { "batch queue processed $processed of $count" }
    check(tick.progress[chapterId]?.pending == 0) { "batch queue left pending jobs" }
}

private fun medianNanosPerList(items: Int, reps: Int, block: () -> Unit): Long {
    repeat(2) { block() }
    val samples = LongArray(5) {
        measureNanoTime { repeat(reps) { block() } } / reps
    }
    return samples.sorted()[2]
}

// Same median-of-5 sampling, but setup/cleanup run outside the timed region so
// the queue numbers measure only the per-page worker loop.
private fun medianNanosPerRound(
    reps: Int,
    setup: () -> Unit,
    block: () -> Unit,
    cleanup: () -> Unit,
): Long {
    repeat(2) {
        setup()
        block()
        cleanup()
    }
    val samples = LongArray(5) {
        var total = 0L
        repeat(reps) {
            setup()
            total += measureNanoTime { block() }
            cleanup()
        }
        total / reps
    }
    return samples.sorted()[2]
}

private fun report(label: String, items: Int, nanos: Long): String {
    val perItem = nanos / items
    val ms = nanos / 1_000_000.0
    System.err.printf("%-26s items=%-5d median=%8.3f ms/list  %7.1f ns/item%n", label, items, ms, perItem.toDouble())
    return "$label=$nanos"
}

fun main(args: Array<String>) {
    check(Core.isNativeLoaded) { "native library not loaded; run with java -Djna.library.path=..." }
    val sizes = if (args.isNotEmpty()) args.map { it.toInt() } else listOf(100, 1000)
    val pageCountForValidation = sizes.max()
    val requests = List(pageCountForValidation) { idx ->
        val bytes = ByteArray(65536) { i -> ((i * 31 + idx * 17) and 0xFF).toByte() }
        RustPageKeyRequest(
            page_index = idx,
            bytes = bytes,
            target_lang = "ja",
            model_id = "model:on-device-ltr",
            prompt_version = 2,
        )
    }

    // Contract check: batch and singular Rust crossings must be byte-identical.
    val batchCheck = batchPageKeys(requests)
    val singularCheck = singularPageKeys(requests)
    check(batchCheck == singularCheck) { "pageKeys batch != singular Rust" }
    val legacyCheck = legacyPageKeys(requests)
    check(legacyCheck.size == requests.size && legacyCheck.all { it.page_hash.length == 64 && it.cache_key.length == 64 })
    println("pageKeys contract ok: batch==singularRust, legacySize=${legacyCheck.size}")

    // Queue contract check: old Kotlin queue and Rust queue hand out the same order
    // and the same progress after a full round.
    run {
        val count = 32
        val legacyQueue = LegacyQueue()
        val legacyChapter = 9_001L
        val legacyJobs = jobsFor(legacyChapter, count)
        check(legacyQueue.enqueueChapter(legacyChapter, legacyJobs) == count)
        legacyQueue.reprioritize(legacyChapter, 0)
        val legacyOrder = ArrayList<String>()
        var job = legacyQueue.nextJob()
        while (job != null) {
            legacyOrder += job.job_id
            legacyQueue.markDone(legacyChapter, success = true)
            legacyQueue.progress(legacyChapter)
            job = legacyQueue.nextJob()
        }
        val legacyProgress = legacyQueue.progress(legacyChapter)

        val rustChapter = legacyChapter
        Core.cancelChapter(rustChapter)
        val rustJobs = jobsFor(rustChapter, count)
        check(Core.enqueueChapter(rustChapter, rustJobs) == count)
        Core.reprioritizeChapter(rustChapter, 0)
        val rustOrder = ArrayList<String>()
        var tick = Core.tickQueue(emptyList(), 1, listOf(rustChapter))
        while (true) {
            val handed = tick.jobs.firstOrNull() ?: break
            rustOrder += handed.job_id
            tick = Core.tickQueue(
                listOf(RustJobOutcome(rustChapter, handed.job_id, true)),
                1,
                listOf(rustChapter),
            )
        }
        val rustProgress = tick.progress[rustChapter]
        Core.cancelChapter(rustChapter)
        check(legacyOrder == rustOrder) { "queue order mismatch: $legacyOrder vs $rustOrder" }
        check(
            legacyProgress.total == rustProgress?.total &&
                legacyProgress.completed == rustProgress.completed &&
                legacyProgress.failed == rustProgress.failed &&
                legacyProgress.pending == rustProgress.pending,
        ) { "queue progress mismatch: $legacyProgress vs $rustProgress" }
        println("queue contract ok: order==legacyKotlin, progress=$rustProgress")
    }

    val results = ArrayList<String>()
    var chapterSeed = 10_000L
    for (items in sizes) {
        val pageRequests = requests.subList(0, items)
        val reps = when {
            items <= 100 -> 10
            items <= 1000 -> 3
            else -> 1
        }

        val legacyPageNanos = medianNanosPerList(items, reps) {
            legacyPageKeys(pageRequests).also { check(it.size == items) }
        }
        results += report("pageKeys.legacyKotlin", items, legacyPageNanos)

        val singularPageNanos = medianNanosPerList(items, reps) {
            singularPageKeys(pageRequests).also { check(it.size == items) }
        }
        results += report("pageKeys.singularRust", items, singularPageNanos)

        val batchPageNanos = medianNanosPerList(items, reps) {
            batchPageKeys(pageRequests).also { check(it.size == items) }
        }
        results += report("pageKeys.batchRust", items, batchPageNanos)

        // Queue benches: enqueue + reprioritize are setup (one list call on both
        // paths) and cancel is cleanup; the timed round is only the per-page worker
        // loop (legacy: markDone + progress + nextJob per page).
        val legacyQueue = LegacyQueue()
        val queueReps = when {
            items <= 100 -> 20
            items <= 1000 -> 5
            else -> 1
        }

        val legacyCid = chapterSeed++
        val legacyQueueNanos = medianNanosPerRound(
            reps = queueReps,
            setup = {
                check(legacyQueue.enqueueChapter(legacyCid, jobsFor(legacyCid, items)) == items)
                legacyQueue.reprioritize(legacyCid, 0)
            },
            block = { legacyQueueRound(legacyQueue, legacyCid, items) },
            cleanup = { legacyQueue.cancelChapter(legacyCid) },
        )
        results += report("queue.legacyKotlin", items, legacyQueueNanos)

        val singularCid = chapterSeed++
        val singularQueueNanos = medianNanosPerRound(
            reps = queueReps,
            setup = {
                Core.cancelChapter(singularCid)
                check(Core.enqueueChapter(singularCid, jobsFor(singularCid, items)) == items)
                Core.reprioritizeChapter(singularCid, 0)
            },
            block = { singularQueueRound(singularCid, items) },
            cleanup = { Core.cancelChapter(singularCid) },
        )
        results += report("queue.singularRust", items, singularQueueNanos)

        val batchCid = chapterSeed++
        val batchQueueNanos = medianNanosPerRound(
            reps = queueReps,
            setup = {
                Core.cancelChapter(batchCid)
                check(Core.enqueueChapter(batchCid, jobsFor(batchCid, items)) == items)
                Core.reprioritizeChapter(batchCid, 0)
            },
            block = { batchQueueRound(batchCid, items) },
            cleanup = { Core.cancelChapter(batchCid) },
        )
        results += report("queue.batchRust", items, batchQueueNanos)
    }
    println(results.joinToString(" "))
}
