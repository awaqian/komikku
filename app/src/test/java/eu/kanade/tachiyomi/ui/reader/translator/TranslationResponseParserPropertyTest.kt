package eu.kanade.tachiyomi.ui.reader.translator

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Invariant: the JSON array a model returns is found no matter what prose or Markdown surrounds it,
 * and a `]` inside a translation never truncates it.
 *
 * The previous implementation took `indexOf('[')` and `lastIndexOf(']')`, so a reply like
 * `Sure [see below]: [{"id":"1",...}]` sliced to `[see below]: [...]` and the whole page failed with
 * a parse error. Trailing prose containing `]` broke it the same way.
 */
class TranslationResponseParserPropertyTest {

    private val json = Json { ignoreUnknownKeys = true }

    /** Mirrors the predicate the translator passes in: an array of objects. */
    private fun isJsonArray(candidate: String): Boolean {
        return runCatching { json.parseToJsonElement(candidate).jsonArray.all { it is JsonObject } }.getOrDefault(false)
    }

    private fun extract(raw: String): String = TranslationResponseParser.extractJsonArraySlice(raw, ::isJsonArray)

    private fun translationsOf(slice: String): List<String> {
        return json.parseToJsonElement(slice).jsonArray.map { element ->
            element.jsonObject.getValue("translation").jsonPrimitive.contentOrNull.orEmpty()
        }
    }

    private fun jsonEscape(text: String): String {
        return text.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n")
    }

    private fun randomText(random: SeededRandom): String {
        val atoms = listOf("a", "b", "]", "[", "{", "}", "\"", "\\", " ", "\n", "\u00e9", "\u4e2d")
        val length = random.nextInt(8)
        return buildString { repeat(length) { append(random.pick(atoms)) } }
    }

    /** A valid array plus the texts it is expected to decode to. */
    private fun randomPayload(random: SeededRandom): Pair<String, List<String>> {
        val count = random.nextInt(6)
        val texts = List(count) { randomText(random) }
        val array = texts.mapIndexed { index, text ->
            """{"id":"b$index","translation":"${jsonEscape(text)}"}"""
        }.joinToString(",", prefix = "[", postfix = "]")
        return array to texts
    }

    private fun randomWrapper(random: SeededRandom): Pair<String, String> {
        val prefixes = listOf(
            "",
            "Here is the translation:\n",
            "Sure [see below]: ",
            "```json\n",
            "```\n",
            "Note [1]:\n",
        )
        val suffixes = listOf(
            "",
            "\n```",
            "\nHope this helps!",
            "\nNote: [1] and [2]",
            "\n]",
        )
        return random.pick(prefixes) to random.pick(suffixes)
    }

    @Test
    fun `payload survives any surrounding prose`() {
        forAll { random ->
            val (array, expected) = randomPayload(random)
            val (prefix, suffix) = randomWrapper(random)
            val slice = extract(prefix + array + suffix)
            assertEquals(expected, translationsOf(slice), "failed for ${prefix.length}+${suffix.length} wrapper")
        }
    }

    @Test
    fun `extracting an already extracted payload changes nothing`() {
        forAll { random ->
            val (array, _) = randomPayload(random)
            val once = extract(array)
            assertEquals(once, extract(once))
        }
    }

    @Test
    fun `the slice is always a substring of the reply`() {
        forAll { random ->
            val (array, _) = randomPayload(random)
            val (prefix, suffix) = randomWrapper(random)
            val raw = prefix + array + suffix
            assertTrue(extract(raw) in raw)
        }
    }

    @Test
    fun `regression - bracket in prose no longer swallows the payload`() {
        val raw = """Sure [see below]: [{"id":"1","translation":"hi"}]"""
        assertEquals("""[{"id":"1","translation":"hi"}]""", extract(raw))
    }

    @Test
    fun `regression - bracket in trailing prose no longer breaks the slice`() {
        val raw = """[{"id":"1","translation":"hi"}] Note: [1] and [2]"""
        assertEquals("""[{"id":"1","translation":"hi"}]""", extract(raw))
    }

    @Test
    fun `regression - numeric reference in prose is not mistaken for the payload`() {
        val raw = """Note [1]: [{"id":"1","translation":"hi"}]"""
        assertEquals("""[{"id":"1","translation":"hi"}]""", extract(raw))
        assertEquals(listOf("hi"), translationsOf(extract(raw)))
    }

    @Test
    fun `bracket inside a translation does not end the slice`() {
        val raw = """[{"id":"1","translation":"a]b"},{"id":"2","translation":"c"}]"""
        assertEquals(raw, extract(raw))
        assertEquals(listOf("a]b", "c"), translationsOf(extract(raw)))
    }

    @Test
    fun `escaped quote inside a translation does not end the slice`() {
        val raw = """[{"id":"1","translation":"he said \"stop]\" now"}]"""
        assertEquals(raw, extract(raw))
        assertEquals(listOf("""he said "stop]" now"""), translationsOf(extract(raw)))
    }

    @Test
    fun `nested objects and arrays do not end the slice early`() {
        val raw = """[{"id":"1","translation":"x","meta":{"a":[1,2]}}]"""
        assertEquals(raw, extract(raw))
    }

    @Test
    fun `truncated reply is returned unchanged instead of throwing`() {
        val raw = """[{"id":"1","translation":"x"}"""
        assertEquals(raw, extract(raw))
    }

    @Test
    fun `reply without any array is returned unchanged`() {
        val raw = "I could not translate that page."
        assertEquals(raw, extract(raw))
    }

    @Test
    fun `fence stripping handles json and plain fences`() {
        assertEquals("[]", TranslationResponseParser.stripCodeFence("```json\n[]\n```"))
        assertEquals("[]", TranslationResponseParser.stripCodeFence("```\n[]\n```"))
        assertEquals("[]", TranslationResponseParser.stripCodeFence("  []  "))
    }

    @Test
    fun `bracket matching reports unbalanced input as missing`() {
        assertEquals(-1, TranslationResponseParser.matchingBracketIndex("[]", 1))
        assertEquals(-1, TranslationResponseParser.matchingBracketIndex("[1,2", 0))
        assertEquals(-1, TranslationResponseParser.matchingBracketIndex("", 0))
        assertEquals(4, TranslationResponseParser.matchingBracketIndex("[1,2]", 0))
        assertEquals(3, TranslationResponseParser.matchingBracketIndex("[[]]", 0))
    }
}
