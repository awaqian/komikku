package mihon.feature.migration.list.search

import com.aallam.similarity.NormalizedLevenshtein
// KMK -->
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.uniffi.SmartSearchQuery
import eu.kanade.tachiyomi.core.rust.uniffi.scoreTitleSimilaritiesMulti
// KMK <--
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.supervisorScope
import tachiyomi.core.common.util.QuerySanitizer.sanitize
import java.util.Locale

typealias SearchAction<T> = suspend (String) -> List<T>

abstract class BaseSmartSearchEngine<T>(
    private val extraSearchParams: String? = null,
    private val eligibleThreshold: Double = MIN_ELIGIBLE_THRESHOLD,
) {
    private val normalizedLevenshtein = NormalizedLevenshtein()

    protected abstract fun getTitle(result: T): String

    protected suspend fun regularSearch(searchAction: SearchAction<T>, title: String): T? {
        // KMK -->
        return baseSearch(searchAction, listOf(title), title) { getTitle(it) }
        // KMK <--
    }

    protected suspend fun deepSearch(searchAction: SearchAction<T>, title: String): T? {
        val cleanedTitle = cleanDeepSearchTitle(title)

        val queries = getDeepSearchQueries(cleanedTitle)

        // KMK -->
        return baseSearch(searchAction, queries, cleanedTitle) { cleanDeepSearchTitle(getTitle(it)) }
        // KMK <--
    }

    // KMK -->
    private suspend fun baseSearch(
        searchAction: SearchAction<T>,
        queries: List<String>,
        scoreQuery: String,
        titleForScore: (T) -> String,
    ): T? {
        val candidatesByQuery = supervisorScope {
            queries.map { query ->
                async(Dispatchers.Default) {
                    val builtQuery = if (!extraSearchParams.isNullOrBlank()) {
                        "$query ${extraSearchParams.trim()}"
                    } else {
                        query
                    }

                    searchAction(
                        builtQuery
                            // KMK -->
                            .sanitize(),
                        // KMK <--
                    )
                }
            }.map { it.await() }
        }

        // Batch score every query's candidate titles in one bridge call; falls back to the
        // per-item Kotlin similarity when the native library is unavailable or the call fails.
        val batchScores = if (
            RustCoreBridge.isNativeLoaded &&
            (queries.size > 1 || candidatesByQuery.any { it.size > 1 })
        ) {
            try {
                scoreTitleSimilaritiesMulti(
                    candidatesByQuery.map { candidates ->
                        SmartSearchQuery(scoreQuery, candidates.map(titleForScore))
                    },
                )
            } catch (_: Throwable) {
                null
            }
        } else {
            null
        }

        val eligibleManga = candidatesByQuery.flatMapIndexed { queryIndex, candidates ->
            candidates.mapIndexedNotNull { candidateIndex, candidate ->
                val distance = if (queries.size > 1 || candidates.size > 1) {
                    batchScores?.getOrNull(queryIndex)?.getOrNull(candidateIndex)
                        ?: normalizedLevenshtein.similarity(scoreQuery, titleForScore(candidate))
                } else {
                    1.0
                }
                SearchEntry(candidate, distance).takeIf { it.distance >= eligibleThreshold }
            }
        }

        return eligibleManga.maxByOrNull { it.distance }?.entry
    }
    // KMK <--

    private fun cleanDeepSearchTitle(title: String): String {
        val preTitle = title.lowercase(Locale.getDefault())

        // Remove text in brackets
        var cleanedTitle = removeTextInBrackets(preTitle, true)
        if (cleanedTitle.length <= 5) { // Title is suspiciously short, try parsing it backwards
            cleanedTitle = removeTextInBrackets(preTitle, false)
        }

        // Strip chapter reference RU
        cleanedTitle = cleanedTitle.replace(chapterRefCyrillicRegexp, " ").trim()

        // Strip non-special characters
        val cleanedTitleEng = cleanedTitle.replace(titleRegex, " ")

        // Do not strip foreign language letters if cleanedTitle is too short
        cleanedTitle = if (cleanedTitleEng.length <= 5) {
            cleanedTitle.replace(titleCyrillicRegex, " ")
        } else {
            cleanedTitleEng
        }

        // Strip splitters and consecutive spaces
        cleanedTitle = cleanedTitle.trim().replace(" - ", " ").replace(consecutiveSpacesRegex, " ").trim()

        return cleanedTitle
    }

    private fun removeTextInBrackets(text: String, readForward: Boolean): String {
        val openingChars = if (readForward) "([<{" else ")]}>"
        val closingChars = if (readForward) ")]}>" else "([<{"
        var depth = 0

        // KMK -->
        val result = buildString {
            for (char in (if (readForward) text else text.reversed())) {
                when {
                    char in openingChars -> depth++
                    char in closingChars && depth > 0 -> {
                        depth-- // Avoid depth going negative on mismatched closing
                        // Unmatched closing bracket (depth = 0) -> treat as normal text
                    }
                    else -> if (depth == 0) {
                        append(char)
                    }
                }
            }
        }
        // If reading backward, the result is reversed
        return if (readForward) result else result.reversed()
        // KMK <--
    }

    private fun getDeepSearchQueries(cleanedTitle: String): List<String> {
        val splitCleanedTitle = cleanedTitle.split(" ")
        val splitSortedByLargest = splitCleanedTitle.sortedByDescending { it.length }

        if (splitCleanedTitle.isEmpty()) {
            return emptyList()
        }

        // Search cleaned title
        // Search two largest words
        // Search largest word
        // Search first two words
        // Search first word
        val searchQueries = listOf(
            listOf(cleanedTitle),
            splitSortedByLargest.take(2),
            splitSortedByLargest.take(1),
            splitCleanedTitle.take(2),
            splitCleanedTitle.take(1),
        )

        return searchQueries
            .map { it.joinToString(" ").trim() }
            .distinct()
    }

    companion object {
        const val MIN_ELIGIBLE_THRESHOLD = 0.4

        private val titleRegex = Regex("[^a-zA-Z0-9- ]")
        private val titleCyrillicRegex = Regex("[^\\p{L}0-9- ]")
        private val consecutiveSpacesRegex = Regex(" +")
        private val chapterRefCyrillicRegexp = Regex("""((- часть|- глава) \d*)""")
    }
}

data class SearchEntry<T>(val entry: T, val distance: Double)
