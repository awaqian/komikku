package eu.kanade.tachiyomi.data.backup

import android.content.Context
import android.net.Uri
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.data.track.TrackerManager
import tachiyomi.domain.source.service.SourceManager
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get

class BackupFileValidator(
    private val context: Context,

    private val sourceManager: SourceManager = Injekt.get(),
    private val trackerManager: TrackerManager = Injekt.get(),
) {

    /**
     * Checks for critical backup file data.
     *
     * @return List of missing sources or missing trackers.
     */
    // KMK -->
    fun validate(uri: Uri, expectedDigestHex: String? = null, password: String? = null): Results {
        // Integrity gate: when the creator recorded a BLAKE3 digest, re-read
        // the written file and verify it through the native batch unpacker.
        // A sealed file is opened with [password] first. Skipped silently
        // when native is unavailable (digest is null then).
        if (expectedDigestHex != null) {
            var fileBytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            if (fileBytes != null &&
                RustCoreBridge.classifyBackup(fileBytes) == RustCoreBridge.BackupFormat.SEALED
            ) {
                fileBytes = password?.let { RustCoreBridge.openBackup(it, fileBytes) }
            }
            val unpacked = fileBytes?.let {
                RustCoreBridge.backupUnpackBatch(listOf(it))?.firstOrNull()
            }
            if (unpacked == null || unpacked.digestHex != expectedDigestHex) {
                throw IllegalStateException("Backup digest mismatch after write")
            }
        }
        // KMK <--
        val backup = try {
            BackupDecoder(context).decode(uri, password)
        } catch (e: Exception) {
            throw IllegalStateException(e)
        }

        val sources = backup.backupSources.associate { it.sourceId to it.name }
        val missingSources = sources
            .filter { sourceManager.get(it.key) == null }
            .values.map {
                val id = it.toLongOrNull()
                if (id == null) {
                    it
                } else {
                    sourceManager.getOrStub(id).toString()
                }
            }
            .distinct()
            .sorted()

        val trackers = backup.backupManga
            .flatMap { it.tracking }
            .map { it.syncId }
            .distinct()
        val missingTrackers = trackers
            .mapNotNull { trackerManager.get(it.toLong()) }
            .filter { !it.isLoggedIn }
            .map { it.name }
            .sorted()

        return Results(missingSources, missingTrackers)
    }

    data class Results(
        val missingSources: List<String>,
        val missingTrackers: List<String>,
    )
}
