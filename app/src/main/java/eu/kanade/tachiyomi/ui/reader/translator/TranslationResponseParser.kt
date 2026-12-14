package eu.kanade.tachiyomi.ui.reader.translator

/**
 * Pure text handling for the JSON the OpenAI-compatible endpoints return.
 *
 * Models routinely answer with prose around the payload ("Here is the translation:") or wrap it in
 * a Markdown code fence, so the reply has to be sliced down to the array before parsing. Kept free of
 * Android types and of the translator's [kotlinx.serialization.json.Json] instance so the slicing
 * rules can be property-tested on the JVM.
 */
internal object TranslationResponseParser {

    /**
     * Slice [raw] down to the JSON array it contains.
     *
     * Candidates are taken from every `[` in order and kept only when [isJsonArray] accepts them, so
     * prose that happens to contain brackets (`Sure [see below]: [{...}]`) no longer swallows the
     * payload. Bracket depth is tracked outside string literals, so a `]` inside a translation does
     * not end the slice early.
     *
     * When nothing parses, the widest bracket range is returned unchanged from the previous
     * implementation, so the caller still reports a parse error instead of silently translating
     * nothing.
     */
    fun extractJsonArraySlice(raw: String, isJsonArray: (String) -> Boolean): String {
        val stripped = stripCodeFence(raw)
        var searchFrom = 0
        while (true) {
            val start = stripped.indexOf('[', searchFrom)
            if (start < 0) break
            val end = matchingBracketIndex(stripped, start)
            if (end > start && isJsonArray(stripped.substring(start, end + 1))) {
                return stripped.substring(start, end + 1)
            }
            searchFrom = start + 1
        }
        val start = stripped.indexOf('[')
        val end = stripped.lastIndexOf(']')
        return if (start >= 0 && end > start) stripped.substring(start, end + 1) else stripped
    }

    /** Drop a leading/trailing Markdown code fence, if any. */
    fun stripCodeFence(raw: String): String {
        return raw.trim()
            .removePrefix("```json")
            .removePrefix("```")
            .removeSuffix("```")
            .trim()
    }

    /**
     * Index of the `]` that closes the `[` at [start], or `-1` when [text] ends first.
     *
     * Brackets inside JSON string literals are ignored, including escaped quotes, so a translation
     * containing `]` cannot truncate the payload.
     */
    fun matchingBracketIndex(text: String, start: Int): Int {
        if (start < 0 || start >= text.length || text[start] != '[') return -1
        var depth = 0
        var inString = false
        var escaped = false
        for (i in start until text.length) {
            val ch = text[i]
            if (inString) {
                when {
                    escaped -> escaped = false
                    ch == '\\' -> escaped = true
                    ch == '"' -> inString = false
                }
            } else {
                when (ch) {
                    '"' -> inString = true
                    '[', '{' -> depth++
                    ']', '}' -> {
                        depth--
                        if (depth == 0) return if (ch == ']') i else -1
                    }
                }
            }
        }
        return -1
    }
}
