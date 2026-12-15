package eu.kanade.tachiyomi.ui.reader.translator

import android.content.Context
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File

/**
 * Persistent page-hash cache for translated speech bubbles.
 *
 * Stored under `cacheDir/komikku_translations/<cacheKey>.json` so reopening a
 * chapter returns cached overlays immediately without hitting the API again
 * and without altering Mihon's backup database schema.
 */
class TranslationCacheStore(
    private val cacheDir: File,
    private val maxCacheBytes: Long = DEFAULT_MAX_CACHE_BYTES,
) {
    constructor(context: Context, maxCacheBytes: Long = DEFAULT_MAX_CACHE_BYTES) : this(
        cacheDir = File(context.cacheDir, "komikku_translations").apply { mkdirs() },
        maxCacheBytes = maxCacheBytes,
    )

    private val ioLock = Any()
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    /**
     * Cached byte total of the `.json` entries, or [UNKNOWN_TOTAL] until it has been measured once.
     * Guarded by [ioLock]. Keeping it lets [put] stay O(1) instead of walking the whole directory.
     */
    private var knownTotalBytes = UNKNOWN_TOTAL

    fun get(cacheKey: String): PageTranslationResult? {
        if (cacheKey.isBlank()) return null
        return synchronized(ioLock) {
            val file = entryFile(cacheKey)
            if (!file.exists()) return@synchronized null
            runCatching {
                file.setLastModified(System.currentTimeMillis())
                json.decodeFromString<PageTranslationResult>(file.readText())
            }.onFailure {
                runCatching { file.delete() }
            }.getOrNull()
        }
    }

    fun put(result: PageTranslationResult) {
        if (result.cacheKey.isBlank()) return
        synchronized(ioLock) {
            runCatching {
                if (!cacheDir.exists()) cacheDir.mkdirs()
                val file = entryFile(result.cacheKey)
                val previousLength = if (file.exists()) file.length() else 0L
                val tmp = File(cacheDir, "${file.name}.tmp")
                tmp.writeText(json.encodeToString(result))
                if (!tmp.renameTo(file)) {
                    tmp.copyTo(file, overwrite = true)
                    tmp.delete()
                }
                if (knownTotalBytes != UNKNOWN_TOTAL) {
                    knownTotalBytes += file.length() - previousLength
                }
                // The budget is only re-checked when the running total actually exceeds it, so the
                // common put costs one `stat` instead of a full list + stat + sort of the directory.
                if (knownTotalBytes == UNKNOWN_TOTAL || knownTotalBytes > maxCacheBytes) {
                    trimIfNeeded()
                }
            }
        }
    }

    fun clearAll(): Int {
        return synchronized(ioLock) {
            val files = cacheDir.listFiles() ?: return@synchronized 0
            var removed = 0
            for (f in files) {
                if (f.isFile && f.delete()) removed++
            }
            knownTotalBytes = 0L
            removed
        }
    }

    fun totalSizeBytes(): Long {
        return synchronized(ioLock) {
            val files = cacheDir.listFiles() ?: return@synchronized 0L
            val total = files.filter { it.isFile && it.extension == "json" }.sumOf { it.length() }
            knownTotalBytes = total
            total
        }
    }

    // KMK -->
    private fun entryFile(cacheKey: String): File {
        // Rust domain batch names the entry; the Kotlin sanitize rule is the fallback.
        val name = RustCoreBridge.domainCacheNames(listOf(cacheKey))?.firstOrNull()
            ?: TranslationCacheKeys.sanitize(cacheKey)
        return File(cacheDir, "$name.json")
    }
    // KMK <--

    private fun trimIfNeeded() {
        val files = cacheDir.listFiles()?.filter { it.isFile && it.extension == "json" }
        if (files == null) {
            knownTotalBytes = 0L
            return
        }

        var total = files.sumOf { it.length() }
        knownTotalBytes = total
        if (total <= maxCacheBytes) return

        val target = (maxCacheBytes * 3L) / 4L
        val oldestFirst = files.sortedBy { it.lastModified() }
        for (f in oldestFirst) {
            if (total <= target) break
            val len = f.length()
            if (f.delete()) {
                total -= len
            }
        }
        knownTotalBytes = total
    }

    companion object {
        const val DEFAULT_MAX_CACHE_BYTES: Long = 256L * 1024L * 1024L

        private const val UNKNOWN_TOTAL = -1L
    }
}
