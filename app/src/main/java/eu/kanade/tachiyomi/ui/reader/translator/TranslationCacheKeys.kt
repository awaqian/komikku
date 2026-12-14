package eu.kanade.tachiyomi.ui.reader.translator

import java.util.zip.CRC32

/**
 * Filesystem-safe naming for translation cache entries.
 *
 * Kept free of Android and serialization dependencies so the naming rule can be exercised by
 * property tests on the JVM; [TranslationCacheStore] only does the I/O around it.
 */
internal object TranslationCacheKeys {
    /** How many leading key characters are kept verbatim so a cache directory stays readable. */
    const val MAX_READABLE_PREFIX: Int = 48

    /** Hex digits of the appended CRC32. */
    private const val CHECKSUM_HEX_DIGITS: Int = 8

    /**
     * Filesystem-safe name for [cacheKey].
     *
     * The previous scheme mapped every non `[a-zA-Z0-9_-]` char to `_`, so different keys such as
     * `" !"` and `"!("` collapsed onto the same `__.json` file and each page served the other's
     * cached translation. A readable prefix plus a CRC32 of the *whole* key keeps names flat and
     * short while making the mapping injective for every key that is not a deliberate CRC collision.
     *
     * The result is at most [MAX_READABLE_PREFIX] + 1 + [CHECKSUM_HEX_DIGITS] characters and only
     * contains `[a-zA-Z0-9_-]`, so it is safe on every filesystem the app writes to.
     */
    fun sanitize(cacheKey: String): String {
        val sb = StringBuilder(minOf(cacheKey.length, MAX_READABLE_PREFIX) + 1 + CHECKSUM_HEX_DIGITS)
        for (ch in cacheKey) {
            if (sb.length >= MAX_READABLE_PREFIX) break
            val safe = (ch in 'a'..'z') || (ch in 'A'..'Z') || (ch in '0'..'9') || ch == '_' || ch == '-'
            sb.append(if (safe) ch else '_')
        }
        val crc = CRC32().apply { update(cacheKey.toByteArray(Charsets.UTF_8)) }
        sb.append('_').append(crc.value.toString(16).padStart(CHECKSUM_HEX_DIGITS, '0'))
        return sb.toString()
    }
}
