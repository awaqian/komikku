// KMK -->
package eu.kanade.tachiyomi.ui.reader.translator

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import uniffi.komikku_domain_rules.chapterIndices
import uniffi.komikku_domain_rules.nextUpdateDay
import uniffi.komikku_domain_rules.reorderableCategories
import uniffi.komikku_domain_rules.retryDelayMs
import uniffi.komikku_domain_rules.translationArray
import uniffi.komikku_domain_rules.translationCacheName
import kotlin.random.Random
import kotlin.system.measureNanoTime

@Volatile
private var result: Any? = null

private object ZeroRandom : Random() {
    override fun nextBits(bitCount: Int): Int = 0
}

private fun measure(label: String, call: (Int) -> Any?) {
    val samples = List(10) {
        measureNanoTime { repeat(2000) { result = call(it) } } / 2000
    }
    println("$label ${samples.sorted()[5]} ns/op")
}

// Positive intervals only. FetchInterval uses the original multiplier after growth.
private fun previousDay(day: Int, interval: Int, corrected: Boolean = false): Long {
    var step = interval
    while (step < 28 && day.floorDiv(step) + 1 > 10) {
        step = (step * 2).coerceAtMost(28)
    }
    val multiplier = if (corrected) step else interval
    return (day.floorDiv(step) + 1) * multiplier.toLong()
}

fun main() {
    val key = "page/".repeat(20)
    val flags = List(256) { it % 2 == 0 }
    val ids = List(64) { it.toLong() }
    val raw = "[1] " + List(16) { """{"text":"hello ]"}""" }.joinToString(",", "[", "]")
    fun slice() = TranslationResponseParser.extractJsonArraySlice(raw) { candidate ->
        runCatching { Json.parseToJsonElement(candidate).jsonArray.all { it is JsonObject } }.getOrDefault(false)
    }
    check(slice() == translationArray(raw))
    check(flags.indices.filter { flags[it] }.map(Int::toLong) == chapterIndices(flags, true))
    check(ids.filterNot { it == 0L } == reorderableCategories(ids))
    check(previousDay(10, 1) == 6L)
    check(previousDay(10, 1, corrected = true) == 12L && nextUpdateDay(10, 1) == 12L)
    check(retryDelayMs(0, 0, Long.MAX_VALUE) == 10000L && retryDelayMs(2, 0, null) == null)
    check(translationCacheName(key).length == 56)
    measure("day.kt") { previousDay(it, 7) }
    measure("day.corrected.kt") { previousDay(it, 7, corrected = true) }
    measure("day.rs") { nextUpdateDay(it, 7) }
    measure("retry.kt") { RetryBackoff.delayMs(it % 2, ZeroRandom) }
    measure("retry.rs") { retryDelayMs(it % 2, 0, null) }
    measure("cache.kt") { TranslationCacheKeys.sanitize(key) }
    measure("cache.rs") { translationCacheName(key) }
    measure("slice.kt") { slice() }
    measure("slice.rs") { translationArray(raw) }
    measure("flags.kt") { flags.indices.filter { flags[it] }.map(Int::toLong) }
    measure("flags.rs") { chapterIndices(flags, true) }
    measure("ids.kt") { ids.filterNot { it == 0L } }
    measure("ids.rs") { reorderableCategories(ids) }
}
// KMK <--
