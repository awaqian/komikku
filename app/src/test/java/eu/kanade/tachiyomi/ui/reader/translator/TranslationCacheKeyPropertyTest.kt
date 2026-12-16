package eu.kanade.tachiyomi.ui.reader.translator

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Invariant: one cache key maps to exactly one cache file, and the file name is always safe.
 *
 * The file name used to be `cacheKey.replace(Regex("[^a-zA-Z0-9_-]"), "_")`, which is not injective:
 * any two keys that only differ in replaced characters collapsed onto the same file, so page A could
 * read page B's translation. [TranslationCacheKeys.sanitize] appends a CRC32 of the full key.
 */
class TranslationCacheKeyPropertyTest {

    private val keyAlphabet = (
        "abcXYZ019_- :*?/)\"<>|\\[]{}~#+!%&@\n\t" +
            "\u00e9\u00fc\u4e2d\u6587\ud83d\ude00"
        ).toList()

    private fun randomKey(random: SeededRandom): String {
        val length = random.nextInt(90)
        return buildString(length) { repeat(length) { append(random.pick(keyAlphabet)) } }
    }

    /** The pre-fix file name, kept here so the counterexamples below stay verifiable. */
    private fun legacyFileName(cacheKey: String): String {
        return cacheKey.replace(Regex("[^a-zA-Z0-9_-]"), "_") + ".json"
    }

    private fun fileName(cacheKey: String): String = TranslationCacheKeys.sanitize(cacheKey) + ".json"

    @Test
    fun `distinct keys never share a file name`() {
        forAll(iterations = 4_000) { random ->
            val keys = HashSet<String>()
            repeat(20) { keys.add(randomKey(random)) }
            val names = HashMap<String, String>()
            keys.forEach { key ->
                val previous = names.put(fileName(key), key)
                assertNull(previous, "keys '$previous' and '$key' share a cache file")
            }
        }
    }

    @Test
    fun `file names stay inside a safe character set and bounded length`() {
        val allowed = Regex("[A-Za-z0-9_-]{1,57}")
        forAll { random ->
            val name = TranslationCacheKeys.sanitize(randomKey(random))
            assertTrue(allowed.matches(name), "unsafe cache name '$name'")
        }
    }

    @Test
    fun `sanitizing is deterministic`() {
        forAll { random ->
            val key = randomKey(random)
            assertEquals(TranslationCacheKeys.sanitize(key), TranslationCacheKeys.sanitize(key))
        }
    }

    @Test
    fun `blank keys still produce a safe file name`() {
        // CRC32 of the empty input is 0, so the name is a constant and never an empty string.
        assertEquals("_00000000", TranslationCacheKeys.sanitize(""))
    }

    @Test
    fun `regression - keys that used to collide now get separate files`() {
        val pairs = listOf(
            " !" to "!(",
            ":*?/)" to "*;+! ",
            "*#_" to "?~:",
        )
        pairs.forEach { (first, second) ->
            assertEquals(legacyFileName(first), legacyFileName(second), "counterexample no longer reproduces")
            assertNotEquals(fileName(first), fileName(second), "'$first' and '$second' still share a file")
        }
    }

    @Test
    fun `readable prefix is kept for plain keys`() {
        val key = "chapter-1-page-2-ja"
        assertTrue(TranslationCacheKeys.sanitize(key).startsWith(key))
    }
}
