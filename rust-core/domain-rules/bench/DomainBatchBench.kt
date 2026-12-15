import eu.kanade.tachiyomi.core.rust.uniffi.DomainBatchRequest
import eu.kanade.tachiyomi.core.rust.uniffi.DomainChapterReadFlag
import eu.kanade.tachiyomi.core.rust.uniffi.DomainRetryAttempt
import eu.kanade.tachiyomi.core.rust.uniffi.DomainScheduleInput
import eu.kanade.tachiyomi.core.rust.uniffi.batchCacheNames
import eu.kanade.tachiyomi.core.rust.uniffi.batchCategoryIds
import eu.kanade.tachiyomi.core.rust.uniffi.batchDomainPlan
import eu.kanade.tachiyomi.core.rust.uniffi.batchReadIndices
import eu.kanade.tachiyomi.core.rust.uniffi.batchResponseSlices
import eu.kanade.tachiyomi.core.rust.uniffi.batchRetryDelays
import eu.kanade.tachiyomi.core.rust.uniffi.batchSchedule
import eu.kanade.tachiyomi.ui.reader.translator.RetryBackoff
import eu.kanade.tachiyomi.ui.reader.translator.TranslationCacheKeys
import eu.kanade.tachiyomi.ui.reader.translator.TranslationResponseParser
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlin.random.Random
import kotlin.system.measureNanoTime

// Host JVM bench for the BATCH wave of the domain rules sector.
//
// Rust numbers are real UniFFI calls through the generated binding (JNA ->
// UniFFI -> Rust), one crossing for the whole list. Kotlin numbers run the
// production helpers (RetryBackoff, TranslationCacheKeys,
// TranslationResponseParser) or the exact FetchInterval/ChapterFilter/
// LibraryScreenModel arithmetic on the same inputs.

private const val WINDOW_LOWER = 1_700_000_000_000L
private const val WINDOW_UPPER = WINDOW_LOWER + 2L * 86_400_000L
private const val READ_MODE_KEEP_UNREAD = 1

@Volatile
private var sink: Any? = null

private class FixedRandom(private val value: Long) : Random() {
    override fun nextBits(bitCount: Int): Int = 0
    override fun nextLong(from: Long, until: Long): Long = value.coerceIn(from, until - 1)
}

private data class KtSchedule(val inWindow: Boolean, val day: Long?, val interval: Int)

private fun increaseIntervalKt(delta: Int, timeSinceLatest: Int, increaseWhenOver: Int): Int {
    if (delta >= 28) return 28
    val cycle = timeSinceLatest.floorDiv(delta) + 1
    return if (cycle > increaseWhenOver) {
        increaseIntervalKt(delta * 2, timeSinceLatest, increaseWhenOver)
    } else {
        delta
    }
}

// FetchInterval.calculateNextUpdate, with the day arithmetic kept in epoch days.
private fun scheduleKt(input: DomainScheduleInput, lower: Long, upper: Long): KtSchedule {
    val interval = if (input.fetchInterval < 0) input.fetchInterval else input.computedInterval
    if (input.nextUpdate in lower..(upper + 1)) {
        return KtSchedule(true, null, interval)
    }
    val absolute = kotlin.math.abs(interval)
    val divisor = if (interval < 0) {
        absolute
    } else {
        increaseIntervalKt(interval, input.timeSinceLatest, 10)
    }
    val cycle = input.timeSinceLatest.floorDiv(divisor)
    return KtSchedule(false, (cycle + 1) * absolute.toLong(), interval)
}

private fun retryKt(attempt: DomainRetryAttempt): Long? {
    if (attempt.attempt >= RetryBackoff.MAX_ATTEMPTS - 1) return null
    val backoff = RetryBackoff.delayMs(attempt.attempt, FixedRandom(attempt.jitterMs.toLong()))
    return attempt.retryAfterMs ?: backoff
}

private fun readKt(flags: List<DomainChapterReadFlag>, mode: Int): List<Long> = when (mode) {
    READ_MODE_KEEP_UNREAD -> flags.filter { !it.read }.map { it.index }
    2 -> flags.filter { it.read }.map { it.index }
    else -> flags.map { it.index }
}

private fun sliceKt(raw: String): String = TranslationResponseParser.extractJsonArraySlice(raw) { candidate ->
    runCatching {
        Json.parseToJsonElement(candidate).jsonArray.all { it is JsonObject }
    }.getOrDefault(false)
}

private fun scheduleInputs(n: Int): List<DomainScheduleInput> = List(n) { idx ->
    val inWindow = idx % 5 == 0
    DomainScheduleInput(
        nextUpdate = if (inWindow) WINDOW_LOWER + 1_000L + idx else 0L,
        timeSinceLatest = 10 + idx % 40,
        computedInterval = 1 + idx % 7,
        fetchInterval = if (idx % 11 == 0) -(1 + idx % 7) else 1 + idx % 7,
    )
}

private fun retryInputs(n: Int): List<DomainRetryAttempt> = List(n) { idx ->
    DomainRetryAttempt(
        attempt = idx % 4,
        jitterMs = idx % 250,
        retryAfterMs = if (idx % 4 == 1) 900L else null,
    )
}

private fun cacheKeys(n: Int): List<String> = List(n) { idx ->
    "page/${idx.toString().padStart(6, '0')}/" + "x".repeat(48)
}

private fun rawResponses(n: Int): List<String> = List(n) { idx ->
    "[1] " + List(16) { """{"text":"hello ] $idx"}""" }.joinToString(",", "[", "]")
}

private fun readFlags(n: Int): List<DomainChapterReadFlag> = List(n) { idx ->
    DomainChapterReadFlag(idx.toLong(), idx % 2 == 0)
}

private fun categoryIds(n: Int): List<Long> = List(n) { idx ->
    if (idx % 17 == 0) 0L else idx.toLong()
}

private const val WARMUP_ITEMS = 50_000
private const val SAMPLES = 9

// Time both sides at the same list size after enough element-iterations to
// leave C1/C2 interpreted tiers behind, then interleave the samples so a CPU
// frequency step hits both sides alike. Returns medians (ns per whole list).
private fun measurePair(
    n: Int,
    reps: Int,
    kotlinBlock: () -> Unit,
    rustBlock: () -> Unit,
): Pair<Long, Long> {
    val warmupCalls = maxOf(50, WARMUP_ITEMS / maxOf(1, n))
    repeat(warmupCalls) {
        kotlinBlock()
        rustBlock()
    }
    val kt = LongArray(SAMPLES)
    val rs = LongArray(SAMPLES)
    repeat(SAMPLES) { sample ->
        kt[sample] = measureNanoTime { repeat(reps) { kotlinBlock() } } / reps
        rs[sample] = measureNanoTime { repeat(reps) { rustBlock() } } / reps
    }
    kt.sort()
    rs.sort()
    return kt[SAMPLES / 2] to rs[SAMPLES / 2]
}

private fun report(rule: String, n: Int, kotlinNs: Long, rustNs: Long) {
    val ktUs = kotlinNs / 1000.0
    val rsUs = rustNs / 1000.0
    val ratio = kotlinNs.toDouble() / rustNs.toDouble()
    println(
        "BENCH rule=$rule n=$n kotlin_ns=$kotlinNs rust_batch_ns=$rustNs " +
            "kotlin_us=${"%.2f".format(ktUs)} rust_batch_us=${"%.2f".format(rsUs)} " +
            "speedup=${"%.2f".format(ratio)}x",
    )
}

private fun benchSize(n: Int) {
    val reps = when {
        n >= 1000 -> 10
        n >= 100 -> 30
        else -> 100
    }

    // Schedule
    run {
        val inputs = scheduleInputs(n)
        val kt = inputs.map { scheduleKt(it, WINDOW_LOWER, WINDOW_UPPER) }
        val rs = batchSchedule(inputs, WINDOW_LOWER, WINDOW_UPPER)
        check(rs.size == kt.size)
        check(rs.indices.all { rs[it].inWindow == kt[it].inWindow && rs[it].day == kt[it].day && rs[it].interval == kt[it].interval })
        val (ktNs, rsNs) = measurePair(
            n,
            reps,
            { sink = inputs.map { scheduleKt(it, WINDOW_LOWER, WINDOW_UPPER) } },
            { sink = batchSchedule(inputs, WINDOW_LOWER, WINDOW_UPPER) },
        )
        report("schedule", n, ktNs, rsNs)
    }

    // Retry backoff
    run {
        val inputs = retryInputs(n)
        val kt = inputs.map { retryKt(it) }
        val rs = batchRetryDelays(inputs).map { it.delayMs }
        check(rs == kt)
        val (ktNs, rsNs) = measurePair(
            n,
            reps,
            { sink = inputs.map { retryKt(it) } },
            { sink = batchRetryDelays(inputs) },
        )
        report("retry", n, ktNs, rsNs)
    }

    // Cache names
    run {
        val keys = cacheKeys(n)
        val kt = keys.map { TranslationCacheKeys.sanitize(it) }
        val rs = batchCacheNames(keys)
        check(rs == kt)
        val (ktNs, rsNs) = measurePair(
            n,
            reps,
            { sink = keys.map { TranslationCacheKeys.sanitize(it) } },
            { sink = batchCacheNames(keys) },
        )
        report("cache_names", n, ktNs, rsNs)
    }

    // Response slices
    run {
        val raws = rawResponses(n)
        val kt = raws.map { sliceKt(it) }
        val rs = batchResponseSlices(raws)
        check(rs == kt)
        val (ktNs, rsNs) = measurePair(
            n,
            reps,
            { sink = raws.map { sliceKt(it) } },
            { sink = batchResponseSlices(raws) },
        )
        report("response_slices", n, ktNs, rsNs)
    }

    // Chapter read filter
    run {
        val flags = readFlags(n)
        val kt = readKt(flags, READ_MODE_KEEP_UNREAD)
        val rs = batchReadIndices(flags, READ_MODE_KEEP_UNREAD)
        check(rs == kt)
        val (ktNs, rsNs) = measurePair(
            n,
            reps,
            { sink = readKt(flags, READ_MODE_KEEP_UNREAD) },
            { sink = batchReadIndices(flags, READ_MODE_KEEP_UNREAD) },
        )
        report("read_indices", n, ktNs, rsNs)
    }

    // Category ids
    run {
        val ids = categoryIds(n)
        val kt = ids.filterNot { it == 0L }
        val rs = batchCategoryIds(ids)
        check(rs == kt)
        val (ktNs, rsNs) = measurePair(
            n,
            reps,
            { sink = ids.filterNot { it == 0L } },
            { sink = batchCategoryIds(ids) },
        )
        report("category_ids", n, ktNs, rsNs)
    }

    // Whole document in one crossing
    run {
        val request = DomainBatchRequest(
            schedule = scheduleInputs(n),
            windowLower = WINDOW_LOWER,
            windowUpper = WINDOW_UPPER,
            retries = retryInputs(n),
            cacheKeys = cacheKeys(n),
            rawResponses = rawResponses(n),
            readFlags = readFlags(n),
            readMode = READ_MODE_KEEP_UNREAD,
            categoryIds = categoryIds(n),
        )
        val kt = {
            sink = listOf(
                request.schedule.map { scheduleKt(it, WINDOW_LOWER, WINDOW_UPPER) },
                request.retries.map { retryKt(it) },
                request.cacheKeys.map { TranslationCacheKeys.sanitize(it) },
                request.rawResponses.map { sliceKt(it) },
                readKt(request.readFlags, request.readMode),
                request.categoryIds.filterNot { it == 0L },
            )
        }
        val rsOnce = batchDomainPlan(request)
        check(rsOnce.schedule.size == n)
        check(rsOnce.retries.size == n)
        check(rsOnce.cacheNames.size == n)
        check(rsOnce.responseSlices.size == n)
        check(rsOnce.readIndices.size == n / 2)
        check(rsOnce.categoryIds.size == n - (n + 16) / 17)
        val (ktNs, rsNs) = measurePair(n, reps, kt, { sink = batchDomainPlan(request) })
        report("domain_plan", n, ktNs, rsNs)
    }
}

fun main(args: Array<String>) {
    val sizes = if (args.isNotEmpty()) {
        args.map { it.toInt() }
    } else {
        listOf(10, 50, 100, 1000)
    }
    println("host=${System.getProperty("os.arch")} java=${System.getProperty("java.version")} sizes=$sizes")
    for (n in sizes) {
        benchSize(n)
    }
}
