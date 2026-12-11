package eu.kanade.tachiyomi.ui.reader.translator

import android.content.Context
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
    context: Context,
    private val maxCacheBytes: Long = 256L * 1024L * 1024L,
) {
    private val ioLock = Any()
    private val cacheDir = File(context.cacheDir, "komikku_translations").apply { mkdirs() }
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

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
                val tmp = File(cacheDir, "${file.name}.tmp")
                tmp.writeText(json.encodeToString(result))
                if (!tmp.renameTo(file)) {
                    tmp.copyTo(file, overwrite = true)
                    tmp.delete()
                }
                trimIfNeeded()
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
            removed
        }
    }

    fun totalSizeBytes(): Long {
        return synchronized(ioLock) {
            val files = cacheDir.listFiles() ?: return@synchronized 0L
            files.filter { it.isFile && it.extension == "json" }.sumOf { it.length() }
        }
    }

    private fun entryFile(cacheKey: String): File {
        val safeName = cacheKey.replace(Regex("[^a-zA-Z0-9_-]"), "_")
        return File(cacheDir, "$safeName.json")
    }

    private fun trimIfNeeded() {
        val files = cacheDir.listFiles()?.filter { it.isFile && it.extension == "json" } ?: return
        var total = files.sumOf { it.length() }
        if (total <= maxCacheBytes) return

        val oldestFirst = files.sortedBy { it.lastModified() }
        for (f in oldestFirst) {
            if (total <= (maxCacheBytes * 3L) / 4L) break
            val len = f.length()
            if (f.delete()) {
                total -= len
            }
        }
    }
}
