package eu.kanade.tachiyomi.core.rust

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import androidx.compose.runtime.Immutable
import kotlinx.serialization.Serializable
import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import eu.kanade.tachiyomi.core.rust.uniffi.BatchOcrBlock as UniFfiBatchOcrBlock
import eu.kanade.tachiyomi.core.rust.uniffi.BatchOcrMergeRequest as UniFfiBatchOcrMergeRequest
import eu.kanade.tachiyomi.core.rust.uniffi.BatchOverlayRequest as UniFfiBatchOverlayRequest
import eu.kanade.tachiyomi.core.rust.uniffi.BatchPrefetchRequest as UniFfiBatchPrefetchRequest
import eu.kanade.tachiyomi.core.rust.uniffi.BatchSplitRequest as UniFfiBatchSplitRequest
import eu.kanade.tachiyomi.core.rust.uniffi.BubbleInput as UniFfiBubbleInput
import eu.kanade.tachiyomi.core.rust.uniffi.BubbleLayout as UniFfiBubbleLayout
import eu.kanade.tachiyomi.core.rust.uniffi.CacheKeyRequest as UniFfiCacheKeyRequest
import eu.kanade.tachiyomi.core.rust.uniffi.ComicInfoData as UniFfiComicInfoData
import eu.kanade.tachiyomi.core.rust.uniffi.DedupMangaEntry as UniFfiDedupMangaEntry
import eu.kanade.tachiyomi.core.rust.uniffi.DomainChapterReadFlag as UniFfiDomainChapterReadFlag
import eu.kanade.tachiyomi.core.rust.uniffi.DomainRetryAttempt as UniFfiDomainRetryAttempt
import eu.kanade.tachiyomi.core.rust.uniffi.DomainScheduleInput as UniFfiDomainScheduleInput
import eu.kanade.tachiyomi.core.rust.uniffi.DownloadMassCandidate as UniFfiDownloadMassCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.DownloadMassInput as UniFfiDownloadMassInput
import eu.kanade.tachiyomi.core.rust.uniffi.DownloadMassQueued as UniFfiDownloadMassQueued
import eu.kanade.tachiyomi.core.rust.uniffi.EpubMetadata as UniFfiEpubMetadata
import eu.kanade.tachiyomi.core.rust.uniffi.ImageDecodePlanRequest as UniFfiImageDecodePlanRequest
import eu.kanade.tachiyomi.core.rust.uniffi.ImagePrefetchCandidate as UniFfiImagePrefetchCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.JobOutcome as UniFfiJobOutcome
import eu.kanade.tachiyomi.core.rust.uniffi.LibraryFilterConfig as UniFfiLibraryFilterConfig
import eu.kanade.tachiyomi.core.rust.uniffi.LibraryFilterItem as UniFfiLibraryFilterItem
import eu.kanade.tachiyomi.core.rust.uniffi.LibraryGroupBucket as UniFfiLibraryGroupBucket
import eu.kanade.tachiyomi.core.rust.uniffi.LibraryQueryComponent as UniFfiLibraryQueryComponent
import eu.kanade.tachiyomi.core.rust.uniffi.LumaImageInput as UniFfiLumaImageInput
import eu.kanade.tachiyomi.core.rust.uniffi.MigrationSourceIdPair as UniFfiMigrationSourceIdPair
import eu.kanade.tachiyomi.core.rust.uniffi.OnnxOcrRequest as UniFfiOnnxOcrRequest
import eu.kanade.tachiyomi.core.rust.uniffi.PageDetectRequest as UniFfiPageDetectRequest
import eu.kanade.tachiyomi.core.rust.uniffi.PageKeyRequest as UniFfiPageKeyRequest
import eu.kanade.tachiyomi.core.rust.uniffi.PageLayoutRequest as UniFfiPageLayoutRequest
import eu.kanade.tachiyomi.core.rust.uniffi.RectF as UniFfiRectF
import eu.kanade.tachiyomi.core.rust.uniffi.SettingInput as UniFfiSettingInput
import eu.kanade.tachiyomi.core.rust.uniffi.SyncAnilistUpdate as UniFfiSyncAnilistUpdate
import eu.kanade.tachiyomi.core.rust.uniffi.SyncChapterKey as UniFfiSyncChapterKey
import eu.kanade.tachiyomi.core.rust.uniffi.SyncChapterPair as UniFfiSyncChapterPair
import eu.kanade.tachiyomi.core.rust.uniffi.SyncEnqueueInput as UniFfiSyncEnqueueInput
import eu.kanade.tachiyomi.core.rust.uniffi.SyncLibraryEnqueueInput as UniFfiSyncLibraryEnqueueInput
import eu.kanade.tachiyomi.core.rust.uniffi.SyncLibraryManga as UniFfiSyncLibraryManga
import eu.kanade.tachiyomi.core.rust.uniffi.SyncMalUpdate as UniFfiSyncMalUpdate
import eu.kanade.tachiyomi.core.rust.uniffi.SyncQueueCandidate as UniFfiSyncQueueCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.SyncQueuedEntry as UniFfiSyncQueuedEntry
import eu.kanade.tachiyomi.core.rust.uniffi.TrackerStatusItem as UniFfiTrackerStatusItem
import eu.kanade.tachiyomi.core.rust.uniffi.TranslationJobSpec as UniFfiTranslationJobSpec
import eu.kanade.tachiyomi.core.rust.uniffi.TranslationProgress as UniFfiTranslationProgress
import eu.kanade.tachiyomi.core.rust.uniffi.UniFfiChapterNameRow as RustChapterNameRow
import eu.kanade.tachiyomi.core.rust.uniffi.batchCacheNames as rustBatchCacheNames
import eu.kanade.tachiyomi.core.rust.uniffi.batchCategoryIds as rustBatchCategoryIds
import eu.kanade.tachiyomi.core.rust.uniffi.batchParseMangaDetails as rustBatchParseMangaDetails
import eu.kanade.tachiyomi.core.rust.uniffi.batchReadIndices as rustBatchReadIndices
import eu.kanade.tachiyomi.core.rust.uniffi.batchResponseSlices as rustBatchResponseSlices
import eu.kanade.tachiyomi.core.rust.uniffi.batchRetryDelays as rustBatchRetryDelays
import eu.kanade.tachiyomi.core.rust.uniffi.batchSchedule as rustBatchSchedule
import eu.kanade.tachiyomi.core.rust.uniffi.cacheKeysBatch as rustCacheKeysBatch
import eu.kanade.tachiyomi.core.rust.uniffi.cbzExtractMappedToFiles as rustCbzExtractMappedToFiles
import eu.kanade.tachiyomi.core.rust.uniffi.chapterPrefetchOrder as rustChapterPrefetchOrder
import eu.kanade.tachiyomi.core.rust.uniffi.comicinfoParsePatchesBatch as rustComicinfoParsePatchesBatch
import eu.kanade.tachiyomi.core.rust.uniffi.comicinfoSerializeXml as rustComicinfoSerializeXml
import eu.kanade.tachiyomi.core.rust.uniffi.coreVersion as rustCoreVersion
import eu.kanade.tachiyomi.core.rust.uniffi.dbLikeContainsPatternsBatch as rustDbLikePatterns
import eu.kanade.tachiyomi.core.rust.uniffi.dbPlanInChunksBatch as rustDbPlanInChunks
import eu.kanade.tachiyomi.core.rust.uniffi.dbSanitizeChapterNamesBatch as rustDbSanitizeChapterNames
import eu.kanade.tachiyomi.core.rust.uniffi.dbSanitizeQueriesBatch as rustDbSanitizeQueries
import eu.kanade.tachiyomi.core.rust.uniffi.dbValidateIdentifiersBatch as rustDbValidateIdentifiers
import eu.kanade.tachiyomi.core.rust.uniffi.decodeAndResize as rustDecodeAndResize
import eu.kanade.tachiyomi.core.rust.uniffi.dedupDetectNewChaptersBatch as rustDedupDetectNewChapters
import eu.kanade.tachiyomi.core.rust.uniffi.dedupDuplicateChapterNumbersBatch as rustDedupDuplicateChapterNumbers
import eu.kanade.tachiyomi.core.rust.uniffi.dedupDuplicateMangaGroupsBatch as rustDedupDuplicateMangaGroups
import eu.kanade.tachiyomi.core.rust.uniffi.dedupKeepIndicesBatch as rustDedupKeepIndices
import eu.kanade.tachiyomi.core.rust.uniffi.detectBubbleCandidates as rustDetectBubbleCandidates
import eu.kanade.tachiyomi.core.rust.uniffi.detectBubblesBatch as rustDetectBubblesBatch
import eu.kanade.tachiyomi.core.rust.uniffi.dominantColorsBatch as rustDominantColorsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.downloadPlanMassBatch as rustDownloadPlanMassBatch
import eu.kanade.tachiyomi.core.rust.uniffi.epubParseBytes as rustEpubParseBytes
import eu.kanade.tachiyomi.core.rust.uniffi.ffiBackupDigestBatch as rustBackupDigestBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiBackupPackBatch as rustBackupPackBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiBackupSummarizeBatch as rustBackupSummarizeBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiBackupUnpackBatch as rustBackupUnpackBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiClassifyBackup as rustClassifyBackup
import eu.kanade.tachiyomi.core.rust.uniffi.ffiDhashLumaBatch as rustDhashLumaBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiDuplicateGroupsFromLumaBatch as rustDuplicateGroupsFromLumaBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiEndpointChatUrl as rustEndpointChatUrl
import eu.kanade.tachiyomi.core.rust.uniffi.ffiOpenBackup as rustOpenBackup
import eu.kanade.tachiyomi.core.rust.uniffi.ffiSealBackup as rustSealBackup
import eu.kanade.tachiyomi.core.rust.uniffi.ffiSettingsNormalizeBatch as rustSettingsNormalizeBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiWasmSourceCall as rustWasmSourceCall
import eu.kanade.tachiyomi.core.rust.uniffi.ffiWasmSourceManifest as rustWasmSourceManifest
import eu.kanade.tachiyomi.core.rust.uniffi.halfStartsBatch as rustHalfStartsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.imageDecodePlansBatch as rustImageDecodePlansBatch
import eu.kanade.tachiyomi.core.rust.uniffi.imagePrefetchPriorityBatch as rustImagePrefetchPriorityBatch
import eu.kanade.tachiyomi.core.rust.uniffi.layoutBubbles as rustLayoutBubbles
import eu.kanade.tachiyomi.core.rust.uniffi.layoutBubblesBatch as rustLayoutBubblesBatch
import eu.kanade.tachiyomi.core.rust.uniffi.libraryFilterBatch as rustLibraryFilterBatch
import eu.kanade.tachiyomi.core.rust.uniffi.libraryGroupBatch as rustLibraryGroupBatch
import eu.kanade.tachiyomi.core.rust.uniffi.librarySearchBatch as rustLibrarySearchBatch
import eu.kanade.tachiyomi.core.rust.uniffi.librarySortBatch as rustLibrarySortBatch
import eu.kanade.tachiyomi.core.rust.uniffi.mergeRegionsBatch as rustMergeRegionsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.onnxOcrBatch as rustOnnxOcrBatch
import eu.kanade.tachiyomi.core.rust.uniffi.pageBytesHash as rustPageBytesHash
import eu.kanade.tachiyomi.core.rust.uniffi.pageHashesBatch as rustPageHashesBatch
import eu.kanade.tachiyomi.core.rust.uniffi.placeOverlaysBatch as rustPlaceOverlaysBatch
import eu.kanade.tachiyomi.core.rust.uniffi.planMigrationBatch as rustPlanMigrationBatch
import eu.kanade.tachiyomi.core.rust.uniffi.prefetchPlansBatch as rustPrefetchPlansBatch
import eu.kanade.tachiyomi.core.rust.uniffi.preparePageKeysBatch as rustPreparePageKeysBatch
import eu.kanade.tachiyomi.core.rust.uniffi.queueCancelChapter as rustQueueCancelChapter
import eu.kanade.tachiyomi.core.rust.uniffi.queueEnqueueChapter as rustQueueEnqueueChapter
import eu.kanade.tachiyomi.core.rust.uniffi.queueMarkDone as rustQueueMarkDone
import eu.kanade.tachiyomi.core.rust.uniffi.queueMarkDoneBatch as rustQueueMarkDoneBatch
import eu.kanade.tachiyomi.core.rust.uniffi.queueNextJob as rustQueueNextJob
import eu.kanade.tachiyomi.core.rust.uniffi.queueNextJobs as rustQueueNextJobs
import eu.kanade.tachiyomi.core.rust.uniffi.queueProgress as rustQueueProgress
import eu.kanade.tachiyomi.core.rust.uniffi.queueProgressBatch as rustQueueProgressBatch
import eu.kanade.tachiyomi.core.rust.uniffi.queueReprioritize as rustQueueReprioritize
import eu.kanade.tachiyomi.core.rust.uniffi.queueTick as rustQueueTick
import eu.kanade.tachiyomi.core.rust.uniffi.rankRecommendationUrlsMulti as rustRankRecommendationUrlsMulti
import eu.kanade.tachiyomi.core.rust.uniffi.remapPinnedSourcesBatch as rustRemapPinnedSourcesBatch
import eu.kanade.tachiyomi.core.rust.uniffi.remapSourceIdsBatch as rustRemapSourceIdsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.sourceParseChapterNumbersBatch as rustSourceParseChapterNumbers
import eu.kanade.tachiyomi.core.rust.uniffi.syncAnilistUpdateVarsBatch as rustSyncAnilistUpdateVarsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncChapterDiffBatch as rustSyncChapterDiffBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncChapterMergeBatch as rustSyncChapterMergeBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncMalUpdateFormBatch as rustSyncMalUpdateFormBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncPlanEnqueueBatch as rustSyncPlanEnqueueBatch
import eu.kanade.tachiyomi.core.rust.uniffi.syncPlanEnqueueLibrary as rustSyncPlanEnqueueLibrary
import eu.kanade.tachiyomi.core.rust.uniffi.trackerParseStatusBatch as rustTrackerParseStatusBatch
import eu.kanade.tachiyomi.core.rust.uniffi.translationCacheKey as rustTranslationCacheKey
import eu.kanade.tachiyomi.core.rust.uniffi.webCookieJarExport as rustWebCookieJarExport
import eu.kanade.tachiyomi.core.rust.uniffi.webCookieJarImport as rustWebCookieJarImport
import eu.kanade.tachiyomi.core.rust.uniffi.webCookieJarMerge as rustWebCookieJarMerge
import eu.kanade.tachiyomi.core.rust.uniffi.webEvalJs as rustWebEvalJs
import eu.kanade.tachiyomi.core.rust.uniffi.webFetch as rustWebFetch
import eu.kanade.tachiyomi.core.rust.uniffi.webLogin as rustWebLogin
import eu.kanade.tachiyomi.core.rust.uniffi.webRequest as rustWebRequest

@Immutable
@Serializable
data class RustNormalizedRect(
    val left: Float,
    val top: Float,
    val right: Float,
    val bottom: Float,
) {
    val width: Float get() = (right - left).coerceAtLeast(0f)
    val height: Float get() = (bottom - top).coerceAtLeast(0f)

    fun clamped(): RustNormalizedRect {
        val l = left.coerceIn(0f, 1f)
        val t = top.coerceIn(0f, 1f)
        val r = right.coerceIn(l, 1f)
        val b = bottom.coerceIn(t, 1f)
        return RustNormalizedRect(l, t, r, b)
    }
}

@Serializable
data class RustLayoutInputBubble(
    val id: String,
    val rect: RustNormalizedRect,
    val text: String,
    val font_scale: Float = 1.0f,
)

@Immutable
@Serializable
data class RustLaidOutBubble(
    val id: String,
    val rect: RustNormalizedRect,
    val lines: List<String>,
    val font_size_sp: Float,
    val line_height_sp: Float,
    val horizontal_padding_dp: Float,
    val vertical_padding_dp: Float,
)

@Serializable
data class RustTranslationJob(
    val job_id: String,
    val chapter_id: Long,
    val page_index: Int,
    val cache_key: String,
    val priority: Int = 100,
)

@Immutable
@Serializable
data class RustChapterProgress(
    val chapter_id: Long = 0L,
    val total: Int = 0,
    val completed: Int = 0,
    val failed: Int = 0,
    val pending: Int = 0,
)

/**
 * Input of a fused page-hash + cache-key crossing ([RustCoreBridge.pageKey] /
 * [RustCoreBridge.pageKeys]).
 */
data class RustPageKeyRequest(
    val page_index: Int,
    val bytes: ByteArray,
    val target_lang: String,
    val model_id: String,
    val prompt_version: Int = 1,
)

/**
 * Page hash + translation cache key for one page, computed in Rust in a single
 * boundary crossing instead of two (`hashPageBytes` + `translationCacheKey`).
 */
@Immutable
@Serializable
data class RustPageKey(
    val page_index: Int,
    val page_hash: String,
    val cache_key: String,
)

/** One finished job reported to [RustCoreBridge.tickQueue]. */
@Immutable
@Serializable
data class RustJobOutcome(
    val chapter_id: Long,
    val job_id: String,
    val success: Boolean,
)

/**
 * Result of [RustCoreBridge.tickQueue]: the jobs handed out for this round plus
 * the progress snapshot the worker loop would have read before the hand-out.
 */
data class RustQueueTick(
    val jobs: List<RustTranslationJob>,
    val progress: Map<Long, RustChapterProgress>,
)

/** One cache-key question for [RustCoreBridge.cacheKeysBatch]. */
data class RustCacheKeyRequest(
    val page_hash: String,
    val target_lang: String,
    val model_id: String,
    val prompt_version: Int = 1,
)

/** One prefetch-window question for [RustCoreBridge.prefetchPlansBatch]. */
data class RustPrefetchRequest(
    val current_index: Int,
    val page_count: Int,
    val forward: Int,
    val backward: Int,
)

/** Prefetch plan: nearest-first indices, first [forward_len] of them ahead. */
data class RustPrefetchPlan(
    val indices: List<Int>,
    val forward_len: Int,
)

/** One page of bubble detection for [RustCoreBridge.detectBubblesBatch]. */
data class RustDetectRequest(
    val page_index: Int,
    val bytes: ByteArray,
    val max_regions: Int = 24,
    val rtl_reading_order: Boolean = true,
)

/** One page of bubble layout for [RustCoreBridge.layoutBubblesBatch]. */
data class RustLayoutPageRequest(
    val page_index: Int,
    val bubbles: List<RustLayoutInputBubble>,
    val viewport_width_dp: Int,
    val viewport_height_dp: Int,
)

/** One manga row for [RustCoreBridge.domainSchedule]; mirrors `FetchInterval` inputs. */
data class RustScheduleInput(
    val nextUpdate: Long,
    val timeSinceLatest: Int,
    val computedInterval: Int,
    val fetchInterval: Int,
)

/** Schedule verdict: keep [RustScheduleInput.nextUpdate] when [inWindow], else add [day] days. */
data class RustScheduleOutput(
    val inWindow: Boolean,
    val day: Long?,
    val interval: Int,
)

/** One retry slot for [RustCoreBridge.domainRetryDelays]; [jitterMs] is sampled by Kotlin. */
data class RustRetryAttempt(
    val attempt: Int,
    val jitterMs: Int,
    val retryAfterMs: Long?,
)

/** Parsed legacy `details.json`; mirrors `tachiyomi.core.metadata.tachiyomi.MangaDetails`. */
data class RustMangaDetails(
    val title: String?,
    val author: String?,
    val artist: String?,
    val description: String?,
    val genre: List<String>?,
    val status: Int?,
)
/** One double-page split question for [RustCoreBridge.halfStartsBatch]. */
data class RustSplitRequest(
    val width: Int,
    val rtl: Boolean,
    val inserted: Boolean,
    val invert: Boolean,
)

// KMK -->
/** One page decode-plan question for [RustCoreBridge.imageDecodePlansBatch]. */
data class RustImageDecodeRequest(
    val srcWidth: Int,
    val srcHeight: Int,
    val targetWidth: Int = 1600,
    val targetHeight: Int = 2400,
    val maxDimension: Int = 0,
    val splitWide: Boolean = false,
    val sidePadding: Int = 0,
)

/** Planned decode for one page; rects are x/y/width/height lists. */
data class RustImageDecodePlan(
    val sampleSize: Int,
    val decodedWidth: Int,
    val decodedHeight: Int,
    val isWide: Boolean,
    val firstRect: List<Int>,
    val secondRect: List<Int>,
    val estBytes: Long,
    val valid: Boolean,
)

/** One prefetch candidate; state 0 ready, 1 queued, 2 missing, 3 error. */
data class RustImagePrefetchCandidate(
    val index: Int,
    val distance: Int,
    val state: Int,
    val estBytes: Long = 0,
)
// KMK <--

/** One page of laid-out bubbles for [RustCoreBridge.placeOverlaysBatch]. */
data class RustOverlayRequest(
    val bubbles: List<RustLaidOutBubble>,
    val viewportWidthPx: Float,
    val viewportHeightPx: Float,
    val density: Float,
)

/** A bubble placed inside the viewport by [RustCoreBridge.placeOverlaysBatch]. */
data class RustPlacedOverlay(
    val id: String,
    val x: Int,
    val y: Int,
    val width: Int,
    val height: Int,
    val fontSizeSp: Float,
    val fits: Boolean,
    val clamped: Boolean,
)

/** One page of OCR blocks for [RustCoreBridge.mergeRegionsBatch]. */
data class RustOcrMergeRequest(
    val bubbles: List<RustNormalizedRect>,
    val blocks: List<Pair<RustNormalizedRect, String>>,
    val rtlReadingOrder: Boolean,
)

/** One merged OCR region from [RustCoreBridge.mergeRegionsBatch]. */
data class RustOcrRegion(
    val id: String,
    val rect: RustNormalizedRect,
    val text: String,
)

/** One recognised block from [RustCoreBridge.onnxOcrPage] (ONNX OCR, ML Kit replacement). */
data class RustOnnxOcrBlock(
    val rect: RustNormalizedRect,
    val text: String,
    val confidence: Float,
)
/** One chapter candidate for the sync enqueue planners. */
data class RustEnqueueCandidate(
    val chapterId: Long,
    val sourceOrder: Long,
    val downloaded: Boolean,
)

/** One entry already in the download queue, for the sync enqueue planners. */
data class RustQueuedEntry(
    val chapterId: Long,
    val sourceId: Long,
    val unmetered: Boolean,
)

/** One manga's enqueue question for [RustCoreBridge.syncPlanEnqueueBatch]. */
data class RustEnqueueInput(
    val candidates: List<RustEnqueueCandidate>,
    val queued: List<RustQueuedEntry>,
    val newSourceId: Long,
    val newSourceUnmetered: Boolean,
    val warnQueuedThreshold: Long,
    val warnPerSourceThreshold: Long,
)

/** One manga in a whole-library enqueue; queue snapshot/thresholds are shared. */
data class RustLibraryEnqueueManga(
    val candidates: List<RustEnqueueCandidate>,
    val newSourceId: Long,
    val newSourceUnmetered: Boolean,
)

/** Enqueue verdict: chapter ids in order plus post-enqueue warning metrics. */
data class RustEnqueuePlan(
    val ids: List<Long>,
    val queuedNonUnmetered: Long,
    val maxPerSource: Long,
    val warnQueued: Boolean,
    val warnPerSource: Boolean,
)

/** One chapter reduced to the fields sync diff/merge compares. */
data class RustChapterKey(
    val url: String,
    val version: Long,
    val sourceOrder: Long,
)

/** A merged chapter reference: pick [url] from the winning side. */
data class RustMergedChapterRef(
    val url: String,
    val localWon: Boolean,
    val sourceOrder: Long?,
)

/** Diff verdict for one manga from [RustCoreBridge.syncChapterDiffBatch]. */
data class RustChapterDiff(
    val differ: Boolean,
    val added: List<RustChapterKey>,
    val removed: List<String>,
    val updated: List<RustChapterKey>,
    val merged: List<RustMergedChapterRef>,
)

/** One AniList track update for [RustCoreBridge.syncAnilistUpdateVarsBatch]. */
data class RustAnilistUpdate(
    val listId: Long,
    val progress: Long,
    val status: String,
    val score: Long,
    val private: Boolean,
)

/** One MyAnimeList track update for [RustCoreBridge.syncMalUpdateFormBatch]. */
data class RustMalUpdate(
    val status: String,
    val isRereading: Boolean,
    val score: Double,
    val lastChapterRead: Double,
    val startDate: String?,
    val finishDate: String?,
)

/** Data-migration plan for [RustCoreBridge.planMigrationBatch]. */
data class RustMigrationPlan(
    val strategy: Int,
    val runIndices: List<Int>,
)
// KMK <--

/**
 * Facade over `komikku_rust_core` UniFFI library with an automatic pure-Kotlin fallback
 * whenever the `.so` is absent (for example on hosts without NDK cross-compile).
 */
object RustCoreBridge {

    val isNativeLoaded: Boolean = runCatching { rustCoreVersion() }.isSuccess

    private fun RustNormalizedRect.toUniFfi() = UniFfiRectF(left, top, right, bottom)

    private fun UniFfiRectF.toRust() = RustNormalizedRect(left, top, right, bottom)

    private fun RustTranslationJob.toUniFfi() =
        UniFfiTranslationJobSpec(job_id, chapter_id, page_index, cache_key, priority)

    private fun UniFfiTranslationJobSpec.toRust() =
        RustTranslationJob(jobId, chapterId, pageIndex, cacheKey, priority)

    private fun UniFfiTranslationProgress.toRust() =
        RustChapterProgress(chapterId, total, completed, failed, pending)

    fun engineSummary(): String {
        return if (isNativeLoaded) {
            val ver = runCatching { rustCoreVersion() }.getOrDefault("unknown")
            "Rust UniFFI v$ver"
        } else {
            "Kotlin fallback (native .so not bundled)"
        }
    }

    fun hashPageBytes(bytes: ByteArray): String {
        if (isNativeLoaded) {
            val res = runCatching { rustPageBytesHash(bytes) }.getOrNull()
            if (!res.isNullOrBlank()) return res
        }
        return sha256Hex(bytes)
    }

    fun translationCacheKey(
        pageHash: String,
        targetLang: String,
        modelId: String,
        promptVersion: Int = 1,
    ): String {
        if (isNativeLoaded) {
            val res = runCatching {
                rustTranslationCacheKey(pageHash, targetLang, modelId, promptVersion)
            }.getOrNull()
            if (!res.isNullOrBlank()) return res
        }
        val payload = "komikku-tr-v1\u0000${pageHash.trim()}\u0000${targetLang.trim().lowercase()}\u0000${modelId.trim()}\u0000$promptVersion"
        return sha256Hex(payload.toByteArray(Charsets.UTF_8))
    }

    /**
     * Page hash + cache key for one page in a single native crossing.
     *
     * Equivalent to `translationCacheKey(hashPageBytes(bytes), ...)`, but the two
     * Rust calls collapse into one, which removes a whole UniFFI round trip per
     * translated page.
     */
    fun pageKey(
        pageIndex: Int,
        bytes: ByteArray,
        targetLang: String,
        modelId: String,
        promptVersion: Int = 1,
    ): RustPageKey = pageKeys(
        listOf(RustPageKeyRequest(pageIndex, bytes, targetLang, modelId, promptVersion)),
    ).first()

    /**
     * Page hashes + cache keys for a whole page list in ONE native crossing.
     *
     * Falls back to the legacy per-page Kotlin path (SHA-256 hash, then the
     * `komikku-tr-v1` payload hash) whenever the `.so` is absent or the native
     * call fails, so the bridge keeps working on hosts without the native core.
     */
    fun pageKeys(requests: List<RustPageKeyRequest>): List<RustPageKey> {
        if (requests.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val res = runCatching {
                rustPreparePageKeysBatch(
                    requests.map {
                        UniFfiPageKeyRequest(
                            it.page_index,
                            it.bytes,
                            it.target_lang,
                            it.model_id,
                            it.prompt_version,
                        )
                    },
                ).map { RustPageKey(it.pageIndex, it.pageHash, it.cacheKey) }
            }.getOrNull()
            if (res != null && res.size == requests.size) return res
        }
        return requests.map { request ->
            val hash = hashPageBytes(request.bytes)
            RustPageKey(
                page_index = request.page_index,
                page_hash = hash,
                cache_key = translationCacheKey(
                    pageHash = hash,
                    targetLang = request.target_lang,
                    modelId = request.model_id,
                    promptVersion = request.prompt_version,
                ),
            )
        }
    }

    /**
     * One worker round in a single native crossing: report the jobs that just
     * finished, snapshot the progress to display, and hand out the next
     * `nextLimit` jobs.
     *
     * Replaces `markDone` + `progress` + `nextJob` (three crossings per processed
     * page). Mutation order matches the worker loop exactly, so the returned
     * snapshot is the one the loop would have read before its next hand-out.
     */
    fun tickQueue(
        done: List<RustJobOutcome>,
        nextLimit: Int = 1,
        progressChapters: List<Long> = emptyList(),
    ): RustQueueTick {
        if (isNativeLoaded) {
            val res = runCatching {
                rustQueueTick(
                    nextLimit,
                    done.map { UniFfiJobOutcome(it.chapter_id, it.job_id, it.success) },
                    progressChapters,
                )
            }.getOrNull()
            if (res != null) {
                return RustQueueTick(
                    jobs = res.jobs.map { it.toRust() },
                    progress = res.progress.associate { it.chapterId to it.toRust() },
                )
            }
        }
        // Pure-Kotlin fallback: same mutation order as the native tick.
        for (entry in done) {
            fallbackQueue.markDone(entry.chapter_id, entry.job_id, entry.success)
        }
        val progress = progressChapters.associateWith { fallbackQueue.progress(it) }
        val limit = nextLimit.coerceIn(0, MAX_BATCH_LIMIT)
        val jobs = ArrayList<RustTranslationJob>(limit)
        repeat(limit) { fallbackQueue.nextJob()?.let(jobs::add) }
        return RustQueueTick(jobs = jobs, progress = progress)
    }

    /** Page hashes for a whole list in one crossing; Kotlin SHA-256 fallback per page. */
    fun pageHashesBatch(pages: List<ByteArray>): List<String> {
        if (pages.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching { rustPageHashesBatch(pages) }.getOrNull()
            if (result != null && result.size == pages.size && result.none(String::isBlank)) return result
        }
        return pages.map { hashPageBytes(it) }
    }

    /** Translation cache keys for a whole list in one crossing; legacy fallback per item. */
    fun cacheKeysBatch(requests: List<RustCacheKeyRequest>): List<String> {
        if (requests.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching {
                rustCacheKeysBatch(
                    requests.map {
                        UniFfiCacheKeyRequest(it.page_hash, it.target_lang, it.model_id, it.prompt_version)
                    },
                )
            }.getOrNull()
            if (result != null && result.size == requests.size && result.none(String::isBlank)) return result
        }
        return requests.map {
            translationCacheKey(it.page_hash, it.target_lang, it.model_id, it.prompt_version)
        }
    }

    /** Prefetch window plan per request in one crossing; Kotlin window fallback. */
    fun prefetchPlansBatch(requests: List<RustPrefetchRequest>): List<RustPrefetchPlan> {
        if (requests.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching {
                rustPrefetchPlansBatch(
                    requests.map {
                        UniFfiBatchPrefetchRequest(it.current_index, it.page_count, it.forward, it.backward)
                    },
                ).map { RustPrefetchPlan(it.indices.map { index -> index.toInt() }, it.forwardLen) }
            }.getOrNull()
            val valid = result != null && result.size == requests.size &&
                result.zip(requests).all { (plan, request) ->
                    plan.forward_len in 0..plan.indices.size &&
                        plan.indices.distinct().size == plan.indices.size &&
                        plan.indices.all { it in 0 until request.page_count } &&
                        request.current_index !in plan.indices
                }
            if (valid) return result
        }
        return requests.map { request ->
            if (request.page_count <= 0 || request.current_index !in 0 until request.page_count) {
                RustPrefetchPlan(emptyList(), 0)
            } else {
                val forward = (
                    request.current_index + 1..minOf(
                        request.page_count - 1,
                        request.current_index + request.forward.coerceAtLeast(0),
                    )
                    ).toList()
                val backward = (
                    request.current_index - 1 downTo maxOf(
                        0,
                        request.current_index - request.backward.coerceAtLeast(0),
                    )
                    ).toList()
                RustPrefetchPlan(forward + backward, forward.size)
            }
        }
    }

    /**
     * Bubble candidates for every page in one crossing, keyed by page index.
     * Fallback is the legacy per-page [detectBubbleCandidates] path.
     */
    fun detectBubblesBatch(requests: List<RustDetectRequest>): Map<Int, List<RustNormalizedRect>> {
        if (requests.isEmpty()) return emptyMap()
        if (isNativeLoaded) {
            val result = runCatching {
                rustDetectBubblesBatch(
                    requests.map {
                        UniFfiPageDetectRequest(it.page_index, it.bytes, it.max_regions, it.rtl_reading_order)
                    },
                ).associate { page -> page.pageIndex to page.rects.map { it.toRust() } }
            }.getOrNull()
            if (result != null && result.keys == requests.map { it.page_index }.toSet()) return result
        }
        return requests.associate { request ->
            request.page_index to detectBubbleCandidates(request.bytes, request.max_regions, request.rtl_reading_order)
        }
    }

    /**
     * Laid-out bubbles for every page in one crossing, keyed by page index.
     * Fallback is the legacy per-page [computeBubbleLayouts] path.
     */
    fun layoutBubblesBatch(requests: List<RustLayoutPageRequest>): Map<Int, List<RustLaidOutBubble>> {
        if (requests.isEmpty()) return emptyMap()
        if (isNativeLoaded) {
            val result = runCatching {
                rustLayoutBubblesBatch(
                    requests.map { request ->
                        UniFfiPageLayoutRequest(
                            request.page_index,
                            request.bubbles.map {
                                UniFfiBubbleInput(it.id, it.rect.toUniFfi(), it.text, it.font_scale)
                            },
                            request.viewport_width_dp,
                            request.viewport_height_dp,
                        )
                    },
                ).associate { page ->
                    page.pageIndex to page.bubbles.map { bubble ->
                        RustLaidOutBubble(
                            bubble.id,
                            bubble.rect.toRust(),
                            bubble.lines,
                            bubble.fontSizeSp,
                            bubble.lineHeightSp,
                            bubble.horizontalPaddingDp,
                            bubble.verticalPaddingDp,
                        )
                    }
                }
            }.getOrNull()
            if (result != null && result.keys == requests.map { it.page_index }.toSet()) return result
        }
        return requests.associate { request ->
            request.page_index to computeBubbleLayouts(
                request.bubbles,
                request.viewport_width_dp,
                request.viewport_height_dp,
            )
        }
    }

    /** Up to [limit] next jobs in one crossing; fallback queue hands out the same way. */
    fun queueNextJobs(limit: Int): List<RustTranslationJob> {
        if (limit <= 0) return emptyList()
        if (isNativeLoaded) {
            runCatching { rustQueueNextJobs(limit).map { it.toRust() } }.getOrNull()?.let { return it }
        }
        return List(limit.coerceAtMost(MAX_BATCH_LIMIT)) { fallbackQueue.nextJob() }.filterNotNull()
    }

    /** Reports finished jobs in one crossing, returning progress per touched chapter. */
    fun queueMarkDoneBatch(done: List<RustJobOutcome>): Map<Long, RustChapterProgress> {
        if (done.isEmpty()) return emptyMap()
        if (isNativeLoaded) {
            val result = runCatching {
                rustQueueMarkDoneBatch(
                    done.map { UniFfiJobOutcome(it.chapter_id, it.job_id, it.success) },
                ).associate { it.chapterId to it.toRust() }
            }.getOrNull()
            if (result != null) return result
        }
        done.forEach { fallbackQueue.markDone(it.chapter_id, it.job_id, it.success) }
        return done.map { it.chapter_id }.distinct().associateWith { fallbackQueue.progress(it) }
    }

    /** Progress snapshot per chapter in one crossing; fallback queue otherwise. */
    fun queueProgressBatch(chapterIds: List<Long>): Map<Long, RustChapterProgress> {
        if (chapterIds.isEmpty()) return emptyMap()
        if (isNativeLoaded) {
            val result = runCatching {
                rustQueueProgressBatch(chapterIds).associate { it.chapterId to it.toRust() }
            }.getOrNull()
            if (result != null && result.keys.containsAll(chapterIds)) return result
        }
        return chapterIds.associateWith { fallbackQueue.progress(it) }
    }

    fun decodeAndResize(
        bytes: ByteArray,
        maxWidth: Int = 1440,
        maxHeight: Int = 2048,
        jpegQuality: Int = 85,
    ): ByteArray {
        if (bytes.isEmpty()) return bytes
        if (isNativeLoaded) {
            val res = runCatching {
                rustDecodeAndResize(bytes, maxWidth, maxHeight, jpegQuality)
            }.getOrNull()
            if (res != null && res.isNotEmpty()) return res
        }
        return fallbackDecodeResize(bytes, maxWidth, maxHeight, jpegQuality)
    }

    fun detectBubbleCandidates(
        bytes: ByteArray,
        maxRegions: Int = 24,
        rtlReadingOrder: Boolean = true,
    ): List<RustNormalizedRect> {
        if (bytes.isEmpty() || maxRegions <= 0) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching {
                rustDetectBubbleCandidates(bytes, maxRegions, rtlReadingOrder)
                    .map { it.toRust() }
            }.getOrNull()
            if (result != null) return result
        }
        return fallbackDetectBubbleCandidates(bytes, maxRegions, rtlReadingOrder)
    }

    fun computeBubbleLayouts(
        bubbles: List<RustLayoutInputBubble>,
        viewportWidthDp: Int,
        viewportHeightDp: Int,
    ): List<RustLaidOutBubble> {
        if (bubbles.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val input = bubbles.map {
                UniFfiBubbleInput(it.id, it.rect.toUniFfi(), it.text, it.font_scale)
            }
            val result = runCatching {
                rustLayoutBubbles(input, viewportWidthDp, viewportHeightDp).map { bubble ->
                    RustLaidOutBubble(
                        bubble.id,
                        bubble.rect.toRust(),
                        bubble.lines,
                        bubble.fontSizeSp,
                        bubble.lineHeightSp,
                        bubble.horizontalPaddingDp,
                        bubble.verticalPaddingDp,
                    )
                }
            }.getOrNull()
            if (result != null) return result
        }
        return fallbackComputeBubbleLayouts(bubbles, viewportWidthDp.toFloat(), viewportHeightDp.toFloat())
    }

    fun enqueueChapter(chapterId: Long, jobs: List<RustTranslationJob>): Int {
        if (jobs.isEmpty()) return 0
        if (isNativeLoaded) {
            val res = runCatching {
                rustQueueEnqueueChapter(chapterId, jobs.map { it.toUniFfi() })
            }.getOrNull()
            if (res != null) return res
        }
        return fallbackQueue.enqueueChapter(chapterId, jobs)
    }

    fun reprioritizeChapter(chapterId: Long, currentPage: Int) {
        if (isNativeLoaded) {
            if (runCatching { rustQueueReprioritize(chapterId, currentPage) }.isSuccess) {
                return
            }
        }
        fallbackQueue.reprioritize(chapterId, currentPage)
    }

    fun nextJob(): RustTranslationJob? {
        if (isNativeLoaded) {
            return runCatching { rustQueueNextJob()?.toRust() }.getOrElse { fallbackQueue.nextJob() }
        }
        return fallbackQueue.nextJob()
    }

    fun markDone(chapterId: Long, jobId: String, success: Boolean) {
        if (isNativeLoaded) {
            if (runCatching { rustQueueMarkDone(chapterId, jobId, success) }.isSuccess) {
                return
            }
        }
        fallbackQueue.markDone(chapterId, jobId, success)
    }

    fun cancelChapter(chapterId: Long) {
        if (isNativeLoaded) {
            if (runCatching { rustQueueCancelChapter(chapterId) }.isSuccess) {
                return
            }
        }
        fallbackQueue.cancelChapter(chapterId)
    }

    fun progress(chapterId: Long): RustChapterProgress {
        if (isNativeLoaded) {
            runCatching { rustQueueProgress(chapterId).toRust() }.getOrNull()?.let { return it }
        }
        return fallbackQueue.progress(chapterId)
    }

    /**
     * Writes [names] of the zip mapped at [address] ([size] bytes, as `ArchiveReader` maps it) to [destinations] in
     * one native call and returns how many leading entries were written and checked. The caller writes the rest the
     * old way, which is every entry when the library is missing or the archive isn't a plain zip.
     */
    fun extractMappedArchiveToFiles(
        address: Long,
        size: Long,
        names: List<String>,
        destinations: List<String>,
    ): Int {
        if (!isNativeLoaded || names.isEmpty() || names.size != destinations.size) return 0
        return runCatching {
            rustCbzExtractMappedToFiles(address.toULong(), size.toULong(), names, destinations).toInt()
        }.getOrDefault(0).coerceIn(0, names.size)
    }

    /** Packed backup: deterministic gzip bytes plus BLAKE3 digest of the raw payload. */
    data class BackupPack(val gzip: ByteArray, val digestHex: String)

    /**
     * Packs every payload (gzip + digest) in one native call. Returns null when
     * the native library is absent or any item fails, so callers fall back to
     * the Kotlin/Okio path unchanged.
     */
    fun backupPackBatch(payloads: List<ByteArray>): List<BackupPack>? {
        if (!isNativeLoaded || payloads.isEmpty()) return null
        val result = runCatching { rustBackupPackBatch(payloads) }.getOrNull() ?: return null
        if (result.size != payloads.size || result.any { !it.ok }) return null
        return result.map { BackupPack(it.gzip, it.digestHex) }
    }

    /**
     * BLAKE3 digest of every payload in one native call; null when native
     * is unavailable. The backup creator keeps the faster Okio gzip and
     * records this digest for the validator's integrity gate.
     */
    fun backupDigestBatch(payloads: List<ByteArray>): List<String>? {
        if (!isNativeLoaded || payloads.isEmpty()) return null
        val result = runCatching { rustBackupDigestBatch(payloads) }.getOrNull() ?: return null
        return result.takeIf { it.size == payloads.size }
    }

    /** Unpacked backup: raw payload plus its BLAKE3 digest. */
    data class BackupUnpack(val raw: ByteArray, val digestHex: String)

    /**
     * Unpacks every blob (gzip or raw protobuf) in one native call. Returns
     * null on native absence or any per-item failure; the caller then uses
     * the legacy Okio decoder, which also owns the JSON-signature errors.
     */
    fun backupUnpackBatch(blobs: List<ByteArray>): List<BackupUnpack>? {
        if (!isNativeLoaded || blobs.isEmpty()) return null
        val result = runCatching { rustBackupUnpackBatch(blobs) }.getOrNull() ?: return null
        if (result.size != blobs.size || result.any { !it.ok }) return null
        return result.map { BackupUnpack(it.raw, it.digestHex) }
    }

    // KMK -->
    /** Import-preview summary of a backup payload from the Rust export codec. */
    data class BackupSummary(
        val mangaCount: Int,
        val categoryCount: Int,
        val chapterCount: Int,
        val mangaTitles: List<String>,
        val error: String,
    )

    /**
     * Summarizes backup payloads (raw protobuf, post-unpack) in one native
     * call; null when native is unavailable so import falls back to the
     * Kotlin decoder alone. Cross-compatible both ways: Rust preserves
     * unknown fields and emits the Kotlin @ProtoNumber schema.
     */
    fun backupSummarizeBatch(payloads: List<ByteArray>): List<BackupSummary>? {
        if (!isNativeLoaded || payloads.isEmpty()) return null
        val result = runCatching { rustBackupSummarizeBatch(payloads) }.getOrNull() ?: return null
        if (result.size != payloads.size) return null
        return result.map {
            BackupSummary(
                mangaCount = it.mangaCount.toInt(),
                categoryCount = it.categoryCount.toInt(),
                chapterCount = it.chapterCount.toInt(),
                mangaTitles = it.mangaTitles,
                error = it.error,
            )
        }
    }
    // KMK <--

    /** One luma plane for the batch perceptual hash. */
    data class LumaImage(val luma: ByteArray, val width: Int, val height: Int)

    /**
     * dHash of every cover in one native call; null entries mark malformed
     * images, a null list means native is unavailable.
     */
    fun dhashLumaBatch(images: List<LumaImage>): List<ULong?>? {
        if (!isNativeLoaded || images.isEmpty()) return null
        return runCatching {
            rustDhashLumaBatch(
                images.map {
                    UniFfiLumaImageInput(it.luma, it.width.toUInt(), it.height.toUInt())
                },
            )
        }.getOrNull()
    }

    /**
     * Duplicate-cover groups (index lists into [images]) from one native
     * hash-then-group crossing. Fallback chain: native dHash batch + Kotlin
     * grouping, then a pure-Kotlin dHash + grouping, so duplicate ordering
     * still works without the `.so`. Groups of one are omitted.
     */
    fun duplicateGroupsFromLumaBatch(
        images: List<LumaImage>,
        maxDistance: Int = 10,
    ): List<List<Int>> {
        if (images.size < 2) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching {
                rustDuplicateGroupsFromLumaBatch(
                    images.map {
                        UniFfiLumaImageInput(it.luma, it.width.toUInt(), it.height.toUInt())
                    },
                    maxDistance.coerceAtLeast(0).toUInt(),
                ).map { group -> group.map { it.toInt() } }
            }.getOrNull()
            if (result != null &&
                result.all { group -> group.size >= 2 && group.all { it in images.indices } }
            ) {
                return result
            }
        }
        val hashes = dhashLumaBatch(images) ?: images.map { fallbackDhashLuma(it) }
        return fallbackDuplicateGroups(hashes, maxDistance.coerceAtLeast(0))
    }

    /** Pure-Kotlin dHash: box-average luma to a 9x8 grid, one bit per neighbour pair. */
    private fun fallbackDhashLuma(image: LumaImage): ULong? {
        val width = image.width
        val height = image.height
        if (width <= 0 || height <= 0 || image.luma.size != width * height) return null
        val grid = IntArray(9 * 8)
        for (row in 0 until 8) {
            val y0 = row * height / 8
            val y1 = maxOf(y0 + 1, (row + 1) * height / 8)
            for (col in 0 until 9) {
                val x0 = col * width / 9
                val x1 = maxOf(x0 + 1, (col + 1) * width / 9)
                var sum = 0L
                var count = 0L
                for (y in y0 until minOf(y1, height)) {
                    for (x in x0 until minOf(x1, width)) {
                        sum += image.luma[y * width + x].toInt() and 0xFF
                        count++
                    }
                }
                grid[row * 9 + col] = if (count == 0L) 0 else (sum / count).toInt()
            }
        }
        var hash = 0uL
        for (row in 0 until 8) {
            for (col in 0 until 8) {
                if (grid[row * 9 + col] > grid[row * 9 + col + 1]) {
                    hash = hash or (1uL shl (row * 8 + col))
                }
            }
        }
        return hash
    }

    /** Connected components of the "Hamming distance <= maxDistance" graph. */
    private fun fallbackDuplicateGroups(hashes: List<ULong?>, maxDistance: Int): List<List<Int>> {
        val parent = IntArray(hashes.size) { it }
        fun find(x: Int): Int {
            var root = x
            while (parent[root] != root) root = parent[root]
            var cur = x
            while (parent[cur] != root) {
                val next = parent[cur]
                parent[cur] = root
                cur = next
            }
            return root
        }
        for (i in hashes.indices) {
            val a = hashes[i] ?: continue
            for (j in i + 1 until hashes.size) {
                val b = hashes[j] ?: continue
                if ((a xor b).countOneBits() <= maxDistance) {
                    val ri = find(i)
                    val rj = find(j)
                    if (ri != rj) parent[maxOf(ri, rj)] = minOf(ri, rj)
                }
            }
        }
        return hashes.indices
            .filter { hashes[it] != null }
            .groupBy { find(it) }
            .values
            .filter { it.size >= 2 }
            .sortedBy { it.first() }
    }

    /** Backup container codes mirroring Rust `BackupFormat::code`. */
    object BackupFormat {
        const val EMPTY = 0
        const val PROTOBUF = 1
        const val GZIP = 2
        const val SEALED = 3
        const val JSON = 4
        const val UNKNOWN = 5
    }

    /**
     * Classifies a backup blob via `ffi_classify_backup`; the Kotlin magic
     * check is the exact fallback when native is absent, so a sealed `KMBK`
     * file is still recognised (and rejected clearly) without the `.so`.
     */
    fun classifyBackup(blob: ByteArray): Int {
        if (isNativeLoaded) {
            runCatching { rustClassifyBackup(blob) }.getOrNull()?.let { return it }
        }
        return when {
            blob.isEmpty() -> BackupFormat.EMPTY
            blob.size >= 2 && blob[0] == 0x1f.toByte() && blob[1] == 0x8b.toByte() -> BackupFormat.GZIP
            blob.size >= 4 && blob.copyOfRange(0, 4).contentEquals("KMBK".toByteArray()) -> BackupFormat.SEALED
            blob.size >= 2 && blob[0] == '{'.code.toByte() &&
                (blob[1] == '}'.code.toByte() || blob[1] == '"'.code.toByte() || blob[1] == '\n'.code.toByte()) ->
                BackupFormat.JSON
            else -> BackupFormat.PROTOBUF
        }
    }

    /**
     * Seals [raw] in the `KMBK` v2 envelope (Argon2id + AES-256-GCM, Rust
     * default costs 19 MiB / t=2 / p=1). Null when native is absent or the
     * seal fails; callers must not silently write plaintext instead.
     */
    fun sealBackup(password: String, raw: ByteArray): ByteArray? {
        if (!isNativeLoaded || password.isEmpty() || raw.isEmpty()) return null
        val result = runCatching {
            rustSealBackup(password, raw, 19_456u, 2u, 1u)
        }.getOrNull() ?: return null
        return result.bytes.takeIf { result.ok && it.isNotEmpty() }
    }

    /**
     * Opens a sealed `KMBK` envelope. Null on native absence, wrong
     * password, or tampering; there is no Kotlin crypto fallback by design.
     */
    fun openBackup(password: String, blob: ByteArray): ByteArray? {
        if (!isNativeLoaded || password.isEmpty() || blob.isEmpty()) return null
        val result = runCatching { rustOpenBackup(password, blob) }.getOrNull() ?: return null
        return result.bytes.takeIf { result.ok && it.isNotEmpty() }
    }

    /**
     * Domain batch rules (schedule / retry / cache names / response slices / read
     * filter / category ids) in one native crossing per list. Every function
     * returns null when the native library is absent, the call fails, or the
     * result shape does not match the input, so callers fall back to the exact
     * Kotlin rule they used before.
     */
    fun domainSchedule(
        inputs: List<RustScheduleInput>,
        windowLower: Long,
        windowUpper: Long,
    ): List<RustScheduleOutput>? {
        if (!isNativeLoaded || inputs.isEmpty()) return null
        val result = runCatching {
            rustBatchSchedule(
                inputs.map {
                    UniFfiDomainScheduleInput(it.nextUpdate, it.timeSinceLatest, it.computedInterval, it.fetchInterval)
                },
                windowLower,
                windowUpper,
            )
        }.getOrNull() ?: return null
        if (result.size != inputs.size) return null
        return result.map { RustScheduleOutput(it.inWindow, it.day, it.interval) }
    }

    /** Delay per attempt; a null entry means the attempt budget is exhausted. */
    fun domainRetryDelays(attempts: List<RustRetryAttempt>): List<Long?>? {
        if (!isNativeLoaded || attempts.isEmpty()) return null
        val result = runCatching {
            rustBatchRetryDelays(attempts.map { UniFfiDomainRetryAttempt(it.attempt, it.jitterMs, it.retryAfterMs) })
        }.getOrNull() ?: return null
        if (result.size != attempts.size) return null
        return result.map { it.delayMs }
    }

    fun domainCacheNames(keys: List<String>): List<String>? {
        if (!isNativeLoaded || keys.isEmpty()) return null
        val result = runCatching { rustBatchCacheNames(keys) }.getOrNull() ?: return null
        return result.takeIf { it.size == keys.size && it.none(String::isBlank) }
    }

    fun domainResponseSlices(raws: List<String>): List<String>? {
        if (!isNativeLoaded || raws.isEmpty()) return null
        val result = runCatching { rustBatchResponseSlices(raws) }.getOrNull() ?: return null
        return result.takeIf { it.size == raws.size }
    }

    /**
     * Positions kept by the chapter read filter. [readMode]: 0 = keep all,
     * 1 = keep unread, 2 = keep read (mirrors the Rust `READ_MODE_*` constants).
     */
    fun domainReadIndices(readFlags: List<Boolean>, readMode: Int): List<Int>? {
        if (!isNativeLoaded || readFlags.isEmpty()) return null
        val result = runCatching {
            rustBatchReadIndices(
                readFlags.mapIndexed { index, read -> UniFfiDomainChapterReadFlag(index.toLong(), read) },
                readMode,
            )
        }.getOrNull() ?: return null
        val indices = result.map { it.toInt() }
        return indices.takeIf { list -> list.all { it in readFlags.indices } && list == list.sorted() }
    }

    fun domainCategoryIds(ids: List<Long>): List<Long>? {
        if (!isNativeLoaded || ids.isEmpty()) return null
        val result = runCatching { rustBatchCategoryIds(ids) }.getOrNull() ?: return null
        return result.takeIf { it.size <= ids.size && 0L !in it }
    }

    /**
     * Batch-parse legacy `details.json` documents in one native crossing.
     * Returns null when native is unavailable or the call fails; a null entry
     * means that document was rejected by the strict Rust parser (unknown or
     * duplicate fields, oversize, invalid UTF-8/JSON), so the caller falls
     * back to the lenient Kotlin decoder for that document unchanged.
     */
    fun parseMangaDetailsBatch(inputs: List<ByteArray>): List<RustMangaDetails?>? {
        if (!isNativeLoaded || inputs.isEmpty()) return null
        val result = runCatching { rustBatchParseMangaDetails(inputs) }.getOrNull() ?: return null
        if (result.size != inputs.size) return null
        return result.map { item ->
            item.details?.let {
                RustMangaDetails(it.title, it.author, it.artist, it.description, it.genre, it.status)
            }
        }
    }

    /**
     * Rank recommendation URLs for every source group in one native crossing:
     * per group, `(url, count)` sorted by count descending, ties by first
     * occurrence — the same order the Kotlin `groupingBy().eachCount()` +
     * stable descending sort produced. Null when native is unavailable, the
     * call fails, or counts do not add up, so the caller falls back to Kotlin.
     */
    fun rankRecommendationUrlsMulti(urlLists: List<List<String>>): List<List<Pair<String, Int>>>? {
        if (!isNativeLoaded || urlLists.isEmpty() || urlLists.all { it.isEmpty() }) return null
        val result = runCatching { rustRankRecommendationUrlsMulti(urlLists) }.getOrNull() ?: return null
        if (result.size != urlLists.size) return null
        val ranked = result.map { group -> group.map { it.url to it.count.toInt() } }
        val valid = ranked.zip(urlLists).all { (group, urls) ->
            group.sumOf { it.second } == urls.size && group.all { it.second > 0 }
        }
        return ranked.takeIf { valid }
    }

    /**
     * Reader batch rules (prefetch order / split offsets / overlay placement /
     * OCR merge / dominant colours) in one native crossing per list. Every
     * function returns null when the native library is absent, the call fails,
     * or the result shape does not match the input, so callers fall back to
     * the exact Kotlin rule they used before.
     */
    fun chapterPrefetchOrder(
        currentIndex: Int,
        pageCount: Int,
        forward: Int,
        backward: Int,
    ): List<Int>? {
        if (!isNativeLoaded || pageCount <= 1 || currentIndex !in 0 until pageCount) return null
        val result = runCatching {
            rustChapterPrefetchOrder(currentIndex, pageCount, forward, backward)
        }.getOrNull() ?: return null
        val order = result.map { it.toInt() }
        val valid = order.size == pageCount - 1 &&
            order.distinct().size == order.size &&
            order.all { it in 0 until pageCount } &&
            currentIndex !in order
        return order.takeIf { valid }
    }

    /** Crop x-offset of every split request: 0 or `width - width / 2`. */
    fun halfStartsBatch(requests: List<RustSplitRequest>): List<Int>? {
        if (!isNativeLoaded || requests.isEmpty() || requests.any { it.width <= 0 }) return null
        val result = runCatching {
            rustHalfStartsBatch(
                requests.map { UniFfiBatchSplitRequest(it.width, it.rtl, it.inserted, it.invert) },
            )
        }.getOrNull() ?: return null
        if (result.size != requests.size) return null
        val starts = result.map { it.toInt() }
        val valid = starts.zip(requests).all { (start, request) ->
            start == 0 || start == request.width - request.width / 2
        }
        return starts.takeIf { valid }
    }

    /**
     * Places every page's bubbles inside its viewport (76..260dp width window,
     * 10sp minimum font, no inset — the constants the Compose layer used).
     * A page whose placement list does not line up with its bubbles makes the
     * whole call null so the caller keeps the Compose geometry.
     */
    fun placeOverlaysBatch(requests: List<RustOverlayRequest>): List<List<RustPlacedOverlay>>? {
        if (!isNativeLoaded || requests.isEmpty() || requests.any { it.bubbles.isEmpty() }) return null
        val result = runCatching {
            rustPlaceOverlaysBatch(
                requests.map { request ->
                    UniFfiBatchOverlayRequest(
                        bubbles = request.bubbles.map { bubble ->
                            UniFfiBubbleLayout(
                                bubble.id,
                                bubble.rect.toUniFfi(),
                                bubble.lines,
                                bubble.font_size_sp,
                                bubble.line_height_sp,
                                bubble.horizontal_padding_dp,
                                bubble.vertical_padding_dp,
                            )
                        },
                        viewportWidthPx = request.viewportWidthPx,
                        viewportHeightPx = request.viewportHeightPx,
                        density = request.density,
                        fontScale = 1.0f,
                        minWidthDp = 76.0f,
                        maxWidthDp = 260.0f,
                        minFontSp = 10.0f,
                        insetPx = 0.0f,
                    )
                },
            )
        }.getOrNull() ?: return null
        if (result.size != requests.size) return null
        val placed = result.map { page ->
            page.map {
                RustPlacedOverlay(it.id, it.x, it.y, it.width, it.height, it.fontSizeSp, it.fits, it.clamped)
            }
        }
        val valid = placed.zip(requests).all { (page, request) ->
            page.size == request.bubbles.size &&
                page.zip(request.bubbles).all { (overlay, bubble) ->
                    overlay.id == bubble.id && overlay.width > 0 && overlay.height > 0 &&
                        overlay.x >= 0 && overlay.y >= 0 && overlay.fontSizeSp > 0f
                }
        }
        return placed.takeIf { valid }
    }

    /**
     * On-device ONNX OCR (PP-OCR det+rec in the Rust core) for one page: the
     * ML Kit replacement. Model files are plain paths under app filesDir so
     * model bytes never cross the bridge. Returns null when native is absent,
     * the models are missing, or inference fails — the caller then falls back
     * to ML Kit for that page. An empty list is a real "no text found" result.
     */
    fun onnxOcrPage(
        pageIndex: Int,
        bytes: ByteArray,
        detModelPath: String,
        recModelPath: String,
        charsetPath: String,
    ): List<RustOnnxOcrBlock>? {
        if (!isNativeLoaded || bytes.isEmpty()) return null
        if (detModelPath.isBlank() || recModelPath.isBlank() || charsetPath.isBlank()) return null
        val result = runCatching {
            rustOnnxOcrBatch(
                listOf(
                    UniFfiOnnxOcrRequest(
                        pageIndex = pageIndex,
                        bytes = bytes,
                        detModelPath = detModelPath,
                        recModelPath = recModelPath,
                        charsetPath = charsetPath,
                    ),
                ),
            )
        }.getOrNull() ?: return null
        val page = result.singleOrNull() ?: return null
        if (page.engine.isEmpty()) return null
        return page.blocks.map { RustOnnxOcrBlock(it.rect.toRust(), it.text, it.confidence) }
    }

    /** Merges OCR blocks into bubble candidates for every page at once. */
    fun mergeRegionsBatch(requests: List<RustOcrMergeRequest>): List<List<RustOcrRegion>>? {
        if (!isNativeLoaded || requests.isEmpty()) return null
        val result = runCatching {
            rustMergeRegionsBatch(
                requests.map { request ->
                    UniFfiBatchOcrMergeRequest(
                        bubbles = request.bubbles.map { it.toUniFfi() },
                        blocks = request.blocks.map { (rect, text) ->
                            UniFfiBatchOcrBlock(rect.toUniFfi(), text)
                        },
                        rtlReadingOrder = request.rtlReadingOrder,
                    )
                },
            )
        }.getOrNull() ?: return null
        if (result.size != requests.size) return null
        return result.map { page ->
            page.map { RustOcrRegion(it.id, it.rect.toRust(), it.text) }
        }
    }

    /**
     * Dominant ARGB colour of every pixel buffer; a null entry means the
     * buffer was empty or fully transparent, a null list means native is
     * unavailable and the caller keeps AndroidX Palette.
     */
    fun dominantColorsBatch(pages: List<IntArray>): List<Int?>? {
        if (!isNativeLoaded || pages.isEmpty() || pages.any { it.isEmpty() }) return null
        val result = runCatching {
            rustDominantColorsBatch(pages.map { pixels -> pixels.map { it.toUInt() } })
        }.getOrNull() ?: return null
        if (result.size != pages.size) return null
        return result.map { it?.toInt() }
    }

    /**
     * Sync batch rules (download enqueue plans / chapter diff+merge /
     * tracker payloads) in one native crossing per list. Every function
     * returns null when the native library is absent, the call fails, or the
     * result shape does not match the input, so callers fall back to the
     * exact Kotlin rule they used before.
     */
    private fun RustEnqueueCandidate.toUniFfi() =
        UniFfiSyncQueueCandidate(chapterId, sourceOrder, downloaded)

    private fun RustQueuedEntry.toUniFfi() = UniFfiSyncQueuedEntry(chapterId, sourceId, unmetered)

    private fun RustChapterKey.toUniFfi() = UniFfiSyncChapterKey(url, version, sourceOrder)

    private fun UniFfiSyncChapterKey.toRust() = RustChapterKey(url, version, sourceOrder)

    fun syncPlanEnqueueBatch(inputs: List<RustEnqueueInput>): List<RustEnqueuePlan>? {
        if (!isNativeLoaded || inputs.isEmpty()) return null
        val result = runCatching {
            rustSyncPlanEnqueueBatch(
                inputs.map { input ->
                    UniFfiSyncEnqueueInput(
                        candidates = input.candidates.map { it.toUniFfi() },
                        queued = input.queued.map { it.toUniFfi() },
                        newSourceId = input.newSourceId,
                        newSourceUnmetered = input.newSourceUnmetered,
                        warnQueuedThreshold = input.warnQueuedThreshold,
                        warnPerSourceThreshold = input.warnPerSourceThreshold,
                    )
                },
            )
        }.getOrNull() ?: return null
        if (result.size != inputs.size) return null
        val plans = result.map {
            RustEnqueuePlan(it.ids, it.queuedNonUnmetered, it.maxPerSource, it.warnQueued, it.warnPerSource)
        }
        val valid = plans.zip(inputs).all { (plan, input) ->
            val candidateIds = input.candidates.map { it.chapterId }.toSet()
            plan.ids.all { it in candidateIds } && plan.ids.distinct().size == plan.ids.size
        }
        return plans.takeIf { valid }
    }

    /** Whole-library enqueue plans with one shared queue snapshot. */
    fun syncPlanEnqueueLibrary(
        queued: List<RustQueuedEntry>,
        warnQueuedThreshold: Long,
        warnPerSourceThreshold: Long,
        manga: List<RustLibraryEnqueueManga>,
    ): List<RustEnqueuePlan>? {
        if (!isNativeLoaded || manga.isEmpty()) return null
        val result = runCatching {
            rustSyncPlanEnqueueLibrary(
                UniFfiSyncLibraryEnqueueInput(
                    queued = queued.map { it.toUniFfi() },
                    warnQueuedThreshold = warnQueuedThreshold,
                    warnPerSourceThreshold = warnPerSourceThreshold,
                    manga = manga.map {
                        UniFfiSyncLibraryManga(
                            candidates = it.candidates.map { candidate -> candidate.toUniFfi() },
                            newSourceId = it.newSourceId,
                            newSourceUnmetered = it.newSourceUnmetered,
                        )
                    },
                ),
            )
        }.getOrNull() ?: return null
        if (result.size != manga.size) return null
        val plans = result.map {
            RustEnqueuePlan(it.ids, it.queuedNonUnmetered, it.maxPerSource, it.warnQueued, it.warnPerSource)
        }
        val valid = plans.zip(manga).all { (plan, entry) ->
            val candidateIds = entry.candidates.map { it.chapterId }.toSet()
            plan.ids.all { it in candidateIds } && plan.ids.distinct().size == plan.ids.size
        }
        return plans.takeIf { valid }
    }

    /** Diff + merge for every manga at once; pairs are (local, remote). */
    fun syncChapterDiffBatch(
        pairs: List<Pair<List<RustChapterKey>, List<RustChapterKey>>>,
    ): List<RustChapterDiff>? {
        if (!isNativeLoaded || pairs.isEmpty()) return null
        val result = runCatching {
            rustSyncChapterDiffBatch(
                pairs.map { (local, remote) ->
                    UniFfiSyncChapterPair(local.map { it.toUniFfi() }, remote.map { it.toUniFfi() })
                },
            )
        }.getOrNull() ?: return null
        if (result.size != pairs.size) return null
        return result.map { outcome ->
            RustChapterDiff(
                differ = outcome.differ,
                added = outcome.added.map { it.toRust() },
                removed = outcome.removed,
                updated = outcome.updated.map { it.toRust() },
                merged = outcome.merged.map { RustMergedChapterRef(it.url, it.localWon, it.sourceOrder) },
            )
        }
    }

    /** Merge-only batch for every manga at once; pairs are (local, remote). */
    fun syncChapterMergeBatch(
        pairs: List<Pair<List<RustChapterKey>, List<RustChapterKey>>>,
    ): List<List<RustMergedChapterRef>>? {
        if (!isNativeLoaded || pairs.isEmpty()) return null
        val result = runCatching {
            rustSyncChapterMergeBatch(
                pairs.map { (local, remote) ->
                    UniFfiSyncChapterPair(local.map { it.toUniFfi() }, remote.map { it.toUniFfi() })
                },
            )
        }.getOrNull() ?: return null
        if (result.size != pairs.size) return null
        val merged = result.map { page ->
            page.map { RustMergedChapterRef(it.url, it.localWon, it.sourceOrder) }
        }
        val valid = merged.zip(pairs).all { (refs, pair) ->
            val urls = (pair.first + pair.second).map { it.url }.toSet()
            refs.all { it.url in urls } && refs.map { it.url }.distinct().size == refs.size
        }
        return merged.takeIf { valid }
    }

    /**
     * AniList update variables JSON per track; a null entry means that track
     * failed in Rust and the caller builds its payload in Kotlin. The UniFFI
     * record carries no start/finish dates (both are null in the JSON), so
     * callers only use this for tracks without reading dates.
     */
    fun syncAnilistUpdateVarsBatch(tracks: List<RustAnilistUpdate>): List<String?>? {
        if (!isNativeLoaded || tracks.isEmpty()) return null
        val result = runCatching {
            rustSyncAnilistUpdateVarsBatch(
                tracks.map {
                    UniFfiSyncAnilistUpdate(it.listId, it.progress, it.status, it.score, it.private)
                },
            )
        }.getOrNull() ?: return null
        if (result.size != tracks.size) return null
        return result.map { it.takeIf(String::isNotBlank) }
    }

    /** MyAnimeList form pairs per track, in the order Kotlin added them. */
    fun syncMalUpdateFormBatch(tracks: List<RustMalUpdate>): List<List<Pair<String, String>>>? {
        if (!isNativeLoaded || tracks.isEmpty()) return null
        val result = runCatching {
            rustSyncMalUpdateFormBatch(
                tracks.map {
                    UniFfiSyncMalUpdate(
                        it.status,
                        it.isRereading,
                        it.score,
                        it.lastChapterRead,
                        it.startDate,
                        it.finishDate,
                    )
                },
            )
        }.getOrNull() ?: return null
        if (result.size != tracks.size || result.any { it.isEmpty() }) return null
        return result.map { pairs -> pairs.map { it.name to it.value } }
    }

    /**
     * Whole-library filter in one native call; ids kept, order preserved.
     * Null when native is unavailable so the caller runs the Kotlin filter.
     */
    fun libraryFilterBatch(
        items: List<UniFfiLibraryFilterItem>,
        config: UniFfiLibraryFilterConfig,
    ): List<Long>? {
        if (!isNativeLoaded || items.isEmpty()) return null
        return runCatching { rustLibraryFilterBatch(items, config) }.getOrNull()
    }

    /** Whole-library search in one native call; null means Kotlin fallback. */
    fun librarySearchBatch(
        items: List<UniFfiLibraryFilterItem>,
        components: List<UniFfiLibraryQueryComponent>,
        checkGenre: Boolean,
        hasTrackServices: Boolean,
    ): List<Long>? {
        if (!isNativeLoaded || items.isEmpty()) return null
        return runCatching {
            rustLibrarySearchBatch(items, components, checkGenre, hasTrackServices)
        }.getOrNull()
    }

    /** Whole-library sort in one native call; null means Kotlin fallback. */
    fun librarySortBatch(
        items: List<UniFfiLibraryFilterItem>,
        sortType: Long,
        ascending: Boolean,
        tagList: List<String>,
    ): List<Long>? {
        if (!isNativeLoaded || items.isEmpty()) return null
        return runCatching { rustLibrarySortBatch(items, sortType, ascending, tagList) }
            .getOrNull()
            ?.takeIf { it.size == items.size }
    }

    /** Whole-library grouping in one native call; null means Kotlin fallback. */
    fun libraryGroupBatch(
        items: List<UniFfiLibraryFilterItem>,
        groupType: Int,
    ): List<UniFfiLibraryGroupBucket>? {
        if (!isNativeLoaded || items.isEmpty()) return null
        return runCatching { rustLibraryGroupBatch(items, groupType) }.getOrNull()
    }

    /** One chapter considered for mass download; estimates <= 0 mean unknown. */
    data class MassDownloadCandidate(
        val chapterId: Long,
        val mangaId: Long,
        val sourceId: Long,
        val sourceOrder: Long,
        val priority: Long,
        val downloaded: Boolean,
        val unmetered: Boolean,
        val estBytes: Long,
        val estPages: Long,
    )

    /** One entry already in the download queue. */
    data class MassDownloadQueued(val chapterId: Long, val sourceId: Long, val unmetered: Boolean)

    /** Global mass-download plan: enqueue order, estimates, warning metrics. */
    data class MassDownloadPlan(
        val ids: List<Long>,
        val perManga: Map<Long, Long>,
        val perSource: Map<Long, Long>,
        val totalEstBytes: Long,
        val totalEstPages: Long,
        val unknownEstimates: Long,
        val dedupDropped: Long,
        val downloadedDropped: Long,
        val queuedDropped: Long,
        val queuedNonUnmetered: Long,
        val maxPerSource: Long,
        val warnQueued: Boolean,
        val warnPerSource: Boolean,
    )

    /**
     * Plans a mass download for every manga at once in one native call:
     * priority order, global dedup, size/page estimates and the queue warning
     * metrics. Returns null when native is unavailable or fails, so callers
     * fall back to the Kotlin queueing path unchanged.
     */
    fun planMassDownload(
        candidates: List<MassDownloadCandidate>,
        queued: List<MassDownloadQueued>,
        warnQueuedThreshold: Long,
        warnPerSourceThreshold: Long,
    ): MassDownloadPlan? {
        if (!isNativeLoaded || candidates.isEmpty()) return null
        val plan = runCatching {
            rustDownloadPlanMassBatch(
                UniFfiDownloadMassInput(
                    candidates = candidates.map {
                        UniFfiDownloadMassCandidate(
                            chapterId = it.chapterId,
                            mangaId = it.mangaId,
                            sourceId = it.sourceId,
                            sourceOrder = it.sourceOrder,
                            priority = it.priority,
                            downloaded = it.downloaded,
                            unmetered = it.unmetered,
                            estBytes = it.estBytes,
                            estPages = it.estPages,
                        )
                    },
                    queued = queued.map {
                        UniFfiDownloadMassQueued(it.chapterId, it.sourceId, it.unmetered)
                    },
                    warnQueuedThreshold = warnQueuedThreshold,
                    warnPerSourceThreshold = warnPerSourceThreshold,
                ),
            )
        }.getOrNull() ?: return null
        return MassDownloadPlan(
            ids = plan.ids,
            perManga = plan.perManga.associate { it.id to it.count },
            perSource = plan.perSource.associate { it.id to it.count },
            totalEstBytes = plan.totalEstBytes,
            totalEstPages = plan.totalEstPages,
            unknownEstimates = plan.unknownEstimates,
            dedupDropped = plan.dedupDropped,
            downloadedDropped = plan.downloadedDropped,
            queuedDropped = plan.queuedDropped,
            queuedNonUnmetered = plan.queuedNonUnmetered,
            maxPerSource = plan.maxPerSource,
            warnQueued = plan.warnQueued,
            warnPerSource = plan.warnPerSource,
        )
    }

    /**
     * Whole data-migration list planned in one native crossing, or null to
     * fall back to the Kotlin strategy factory. Strategy: 0 noop,
     * 1 initial (only ALWAYS), 2 version range; indices in execution order.
     */
    fun planMigrationBatch(old: Int, new: Int, versions: List<Float>): RustMigrationPlan? {
        if (!isNativeLoaded) return null
        val result = runCatching { rustPlanMigrationBatch(old, new, versions) }.getOrNull()
            ?: return null
        if (result.strategy !in 0..2) return null
        if (result.runIndices.any { it < 0 || it >= versions.size }) return null
        if (result.runIndices.distinct().size != result.runIndices.size) return null
        return RustMigrationPlan(result.strategy, result.runIndices.map { it.toInt() })
    }

    /** Source ids remapped through sequential renames, or null for Kotlin. */
    fun remapSourceIdsBatch(ids: List<Long>, pairs: List<Pair<Long, Long>>): List<Long>? {
        if (!isNativeLoaded || ids.isEmpty() || pairs.isEmpty()) return null
        val result = runCatching {
            rustRemapSourceIdsBatch(ids, pairs.map { UniFfiMigrationSourceIdPair(it.first, it.second) })
        }.getOrNull() ?: return null
        return result.takeIf { it.size == ids.size }
    }

    /** Pinned-source set after sequential renames, or null for Kotlin. */
    fun remapPinnedSourcesBatch(
        pinned: Set<String>,
        pairs: List<Pair<Long, Long>>,
    ): Set<String>? {
        if (!isNativeLoaded || pinned.isEmpty() || pairs.isEmpty()) return null
        val result = runCatching {
            rustRemapPinnedSourcesBatch(
                pinned.toList(),
                pairs.map { UniFfiMigrationSourceIdPair(it.first, it.second) },
            )
        }.getOrNull() ?: return null
        return result.toSet()
    }
    // KMK -->
    /**
     * Unified TrackStatus ints for (trackerId, status) pairs in one crossing;
     * -1 means Kotlin null. Null result = native unavailable, caller falls back.
     */
    fun trackerParseStatusBatch(items: List<Pair<Long, Long>>): List<Long>? {
        if (!isNativeLoaded || items.isEmpty()) return null
        val result = runCatching {
            rustTrackerParseStatusBatch(items.map { UniFfiTrackerStatusItem(it.first, it.second) })
        }.getOrNull() ?: return null
        if (result.size != items.size) return null
        return result
    }
    // KMK <--
    // KMK <--

    private fun sha256Hex(bytes: ByteArray): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
        val sb = StringBuilder(digest.size * 2)
        for (b in digest) {
            val v = b.toInt() and 0xFF
            sb.append(HEX_CHARS[v ushr 4])
            sb.append(HEX_CHARS[v and 0x0F])
        }
        return sb.toString()
    }

    private fun fallbackDecodeResize(
        bytes: ByteArray,
        maxWidth: Int,
        maxHeight: Int,
        jpegQuality: Int,
    ): ByteArray {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val w = bounds.outWidth
        val h = bounds.outHeight
        if (w <= 0 || h <= 0) return bytes
        if (w <= maxWidth && h <= maxHeight) return bytes

        var sample = 1
        while (w / (sample * 2) >= maxWidth || h / (sample * 2) >= maxHeight) {
            sample *= 2
        }
        val opts = BitmapFactory.Options().apply { inSampleSize = sample }
        val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return bytes
        val scale = min(maxWidth.toFloat() / decoded.width, maxHeight.toFloat() / decoded.height).coerceAtMost(1f)
        val targetW = (decoded.width * scale).roundToInt().coerceAtLeast(1)
        val targetH = (decoded.height * scale).roundToInt().coerceAtLeast(1)
        val scaled = if (targetW < decoded.width || targetH < decoded.height) {
            Bitmap.createScaledBitmap(decoded, targetW, targetH, true).also {
                if (it != decoded) decoded.recycle()
            }
        } else {
            decoded
        }
        return ByteArrayOutputStream().use { out ->
            scaled.compress(Bitmap.CompressFormat.JPEG, jpegQuality.coerceIn(40, 98), out)
            scaled.recycle()
            out.toByteArray()
        }
    }

    private fun fallbackDetectBubbleCandidates(
        bytes: ByteArray,
        maxRegions: Int,
        rtlReadingOrder: Boolean,
    ): List<RustNormalizedRect> {
        val opts = BitmapFactory.Options().apply { inSampleSize = 4 }
        val raw = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return emptyList()
        val aw = 320.coerceAtMost(raw.width).coerceAtLeast(16)
        val ah = ((raw.height.toFloat() / raw.width.coerceAtLeast(1)) * aw).roundToInt().coerceIn(16, 420)
        val scaled = Bitmap.createScaledBitmap(raw, aw, ah, true)
        if (scaled != raw) raw.recycle()

        val total = aw * ah
        val luma = IntArray(total)
        val bright = BooleanArray(total)
        val px = IntArray(total)
        scaled.getPixels(px, 0, aw, 0, 0, aw, ah)
        scaled.recycle()

        for (i in 0 until total) {
            val c = px[i]
            val yVal = (Color.red(c) * 299 + Color.green(c) * 587 + Color.blue(c) * 114) / 1000
            luma[i] = yVal
            bright[i] = yVal >= 208
        }

        val visited = BooleanArray(total)
        val queue = IntArray(total)
        val results = ArrayList<RustNormalizedRect>()

        for (sy in 0 until ah) {
            for (sx in 0 until aw) {
                val start = sy * aw + sx
                if (!bright[start] || visited[start]) continue
                visited[start] = true
                var head = 0
                var tail = 0
                queue[tail++] = start
                var minX = sx
                var maxX = sx
                var minY = sy
                var maxY = sy
                var touchesEdge = false
                var count = 0

                while (head < tail) {
                    val idx = queue[head++]
                    count++
                    val x = idx % aw
                    val y = idx / aw
                    if (x < minX) minX = x
                    if (x > maxX) maxX = x
                    if (y < minY) minY = y
                    if (y > maxY) maxY = y
                    if (x == 0 || y == 0 || x == aw - 1 || y == ah - 1) touchesEdge = true

                    if (x > 0 && bright[idx - 1] && !visited[idx - 1]) {
                        visited[idx - 1] = true

                        queue[tail++] = idx - 1
                    }
                    if (x + 1 < aw && bright[idx + 1] && !visited[idx + 1]) {
                        visited[idx + 1] = true

                        queue[tail++] = idx + 1
                    }
                    if (y > 0 && bright[idx - aw] && !visited[idx - aw]) {
                        visited[idx - aw] = true

                        queue[tail++] = idx - aw
                    }
                    if (y + 1 < ah && bright[idx + aw] && !visited[idx + aw]) {
                        visited[idx + aw] = true

                        queue[tail++] = idx + aw
                    }
                }

                val bw = (maxX - minX + 1).toFloat()
                val bh = (maxY - minY + 1).toFloat()
                val areaNorm = (bw * bh) / total.toFloat()
                val fill = count.toFloat() / (bw * bh)
                val aspect = bw / bh
                if (areaNorm < 0.004f || areaNorm > 0.35f) continue
                if (touchesEdge && areaNorm > 0.14f) continue
                if (aspect < 0.22f || aspect > 4.5f || fill < 0.45f) continue

                var innerTotal = 0
                var innerDark = 0
                val padX = (bw * 0.12f).toInt().coerceAtMost(4)
                val padY = (bh * 0.12f).toInt().coerceAtMost(4)
                for (yy in (minY + padY).coerceAtMost(maxY)..(maxY - padY).coerceAtLeast(minY)) {
                    for (xx in (minX + padX).coerceAtMost(maxX)..(maxX - padX).coerceAtLeast(minX)) {
                        innerTotal++
                        if (luma[yy * aw + xx] < 135) innerDark++
                    }
                }
                val inkRatio = if (innerTotal > 0) innerDark.toFloat() / innerTotal else 0f
                if (inkRatio !in 0.015f..0.52f) continue

                results.add(
                    RustNormalizedRect(
                        left = minX.toFloat() / aw,
                        top = minY.toFloat() / ah,
                        right = (maxX + 1).toFloat() / aw,
                        bottom = (maxY + 1).toFloat() / ah,
                    ).clamped(),
                )
            }
        }

        val sorted = results.sortedWith { a, b ->
            val ra = floor(a.top * 6f).toInt()
            val rb = floor(b.top * 6f).toInt()
            if (ra != rb) {
                ra.compareTo(rb)
            } else if (rtlReadingOrder) {
                b.right.compareTo(a.right)
            } else {
                a.left.compareTo(b.left)
            }
        }
        return sorted.take(maxRegions)
    }

    private fun fallbackComputeBubbleLayouts(
        bubbles: List<RustLayoutInputBubble>,
        viewportWidthDp: Float,
        viewportHeightDp: Float,
    ): List<RustLaidOutBubble> {
        val vw = max(viewportWidthDp, 240f)
        val vh = max(viewportHeightDp, 320f)
        val hPad = 6f
        val vPad = 5f
        val out = bubbles.map { item ->
            var r = item.rect.clamped()
            if (r.width < 0.14f) {
                val cx = (r.left + r.right) * 0.5f
                r = r.copy(left = (cx - 0.07f).coerceAtLeast(0.01f), right = (cx + 0.07f).coerceAtMost(0.99f))
            }
            if (r.height < 0.055f) {
                val cy = (r.top + r.bottom) * 0.5f
                r = r.copy(top = (cy - 0.0275f).coerceAtLeast(0.01f), bottom = (cy + 0.0275f).coerceAtMost(0.99f))
            }
            val boxW = (r.width * vw - hPad * 2f).coerceAtLeast(28f)
            val boxH = (r.height * vh - vPad * 2f).coerceAtLeast(20f)
            val scale = item.font_scale.coerceIn(0.7f, 1.6f)

            var chosenSize = 11f * scale
            var chosenLines = wrapWords(item.text, (boxW / (chosenSize * 0.56f)).toInt())
            var candidate = 17f * scale
            while (candidate >= 10f * scale) {
                val chars = (boxW / (candidate * 0.56f)).toInt().coerceAtLeast(4)
                val lines = wrapWords(item.text, chars)
                if (lines.size * candidate * 1.24f <= boxH) {
                    chosenSize = candidate
                    chosenLines = lines
                    break
                }
                candidate -= 0.75f
            }
            val lineHeight = chosenSize * 1.24f
            val neededNormH = (chosenLines.size * lineHeight + vPad * 2f) / vh
            if (neededNormH > r.height) {
                val extra = min(neededNormH - r.height, 0.12f)
                r = r.copy(
                    top = (r.top - extra * 0.5f).coerceAtLeast(0.01f),
                    bottom = (r.bottom + extra * 0.5f).coerceAtMost(0.99f),
                ).clamped()
            }
            RustLaidOutBubble(
                id = item.id,
                rect = r,
                lines = chosenLines,
                font_size_sp = chosenSize,
                line_height_sp = lineHeight,
                horizontal_padding_dp = hPad,
                vertical_padding_dp = vPad,
            )
        }.toMutableList()

        // Moving a box down can put it back under a box an earlier pair already cleared, so
        // sweep to a fixed point instead of running once. Each box may travel at most 0.35
        // of the page from where the text fit put it: past that the translation sits nearer
        // its neighbour's bubble than its own. Kept in step with `layout.rs`.
        val originTop = out.map { it.rect.top }
        for (pass in 0 until 8) {
            var moved = false
            for (i in out.indices) {
                for (j in i + 1 until out.size) {
                    val a = out[i].rect
                    val b = out[j].rect
                    if (a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom) {
                        val h = min(b.height, 0.98f)
                        val target = min(
                            min(a.bottom + 0.008f, (0.99f - h).coerceAtLeast(0.01f)),
                            originTop[j] + 0.35f,
                        )
                        if (target > b.top + 1e-6f) {
                            out[j] = out[j].copy(rect = b.copy(top = target, bottom = min(target + h, 0.99f)))
                            moved = true
                        }
                    }
                }
            }
            if (!moved) break
        }
        return out
    }

    private fun wrapWords(text: String, maxChars: Int): List<String> {
        val limit = maxChars.coerceAtLeast(4)
        val lines = ArrayList<String>()
        var current = StringBuilder()
        for (word in text.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }) {
            if (current.isEmpty()) {
                if (word.length <= limit) {
                    current.append(word)
                } else {
                    word.chunked(limit).forEach { chunk ->
                        if (chunk.length == limit) lines.add(chunk) else current.append(chunk)
                    }
                }
            } else if (current.length + 1 + word.length <= limit) {
                current.append(' ').append(word)
            } else {
                lines.add(current.toString())
                current = StringBuilder()
                if (word.length <= limit) {
                    current.append(word)
                } else {
                    word.chunked(limit).forEach { chunk ->
                        if (chunk.length == limit) lines.add(chunk) else current.append(chunk)
                    }
                }
            }
        }
        if (current.isNotEmpty()) lines.add(current.toString())
        if (lines.isEmpty()) lines.add("")
        return lines
    }

    private class FallbackQueue {
        private val pending = ArrayList<RustTranslationJob>()
        private val seenKeys = HashSet<String>()
        private val totals = ConcurrentHashMap<Long, Int>()
        private val completed = ConcurrentHashMap<Long, Int>()
        private val failed = ConcurrentHashMap<Long, Int>()

        @Synchronized
        fun enqueueChapter(chapterId: Long, jobs: List<RustTranslationJob>): Int {
            var added = 0
            for (job in jobs) {
                val key = "$chapterId:${job.page_index}:${job.cache_key}"
                if (seenKeys.add(key)) {
                    pending.add(job)
                    added++
                }
            }
            totals[chapterId] = (totals[chapterId] ?: 0) + added
            sort()
            return added
        }

        @Synchronized
        fun reprioritize(chapterId: Long, currentPage: Int) {
            for (i in pending.indices) {
                val j = pending[i]
                if (j.chapter_id == chapterId) {
                    val p = when {
                        j.page_index == currentPage -> 10_000
                        j.page_index > currentPage -> (5_000 - (j.page_index - currentPage) * 10).coerceAtLeast(100)
                        else -> (2_000 - (currentPage - j.page_index) * 10).coerceAtLeast(10)
                    }
                    pending[i] = j.copy(priority = p)
                }
            }
            sort()
        }

        @Synchronized
        fun nextJob(): RustTranslationJob? = if (pending.isEmpty()) null else pending.removeAt(0)

        @Synchronized
        fun markDone(chapterId: Long, @Suppress("UNUSED_PARAMETER") jobId: String, success: Boolean) {
            if (success) {
                completed[chapterId] = (completed[chapterId] ?: 0) + 1
            } else {
                failed[chapterId] = (failed[chapterId] ?: 0) + 1
            }
        }

        @Synchronized
        fun cancelChapter(chapterId: Long) {
            pending.removeAll { it.chapter_id == chapterId }
            seenKeys.removeAll { it.startsWith("$chapterId:") }
            totals.remove(chapterId)
            completed.remove(chapterId)
            failed.remove(chapterId)
        }

        @Synchronized
        fun progress(chapterId: Long): RustChapterProgress {
            val pendingCount = pending.count { it.chapter_id == chapterId }
            return RustChapterProgress(
                chapter_id = chapterId,
                total = totals[chapterId] ?: 0,
                completed = completed[chapterId] ?: 0,
                failed = failed[chapterId] ?: 0,
                pending = pendingCount,
            )
        }

        private fun sort() {
            pending.sortWith(compareByDescending<RustTranslationJob> { it.priority }.thenBy { it.page_index })
        }
    }

    // KMK -->
    /** Sanitized chapter names for a whole list; null when native is unavailable. */
    fun dbSanitizeChapterNames(names: List<String>, mangaTitle: String): List<String>? {
        if (!isNativeLoaded || names.isEmpty()) return null
        return runCatching { rustDbSanitizeChapterNames(names, mangaTitle) }
            .getOrNull()
            ?.takeIf { it.size == names.size }
    }

    /** Sanitized search queries; null when native is unavailable. */
    fun dbSanitizeQueries(queries: List<String>, removePrefix: String = ""): List<String>? {
        if (!isNativeLoaded || queries.isEmpty()) return null
        return runCatching { rustDbSanitizeQueries(queries, removePrefix) }
            .getOrNull()
            ?.takeIf { it.size == queries.size }
    }

    /** Escaped contains-match LIKE patterns; null when native is unavailable. */
    fun dbLikeContainsPatterns(queries: List<String>): List<String>? {
        if (!isNativeLoaded || queries.isEmpty()) return null
        return runCatching { rustDbLikePatterns(queries) }
            .getOrNull()
            ?.takeIf { it.size == queries.size }
    }

    /** `IN (...)` id chunks under SQLite's variable limit; null when native is unavailable. */
    fun dbPlanInChunks(ids: List<Long>, chunkSize: UInt = 900u): List<List<Long>>? {
        if (!isNativeLoaded || ids.isEmpty()) return null
        return runCatching { rustDbPlanInChunks(ids, chunkSize) }
            .getOrNull()
            ?.takeIf { chunks -> chunks.sumOf { it.size } == ids.size }
    }

    /** Schema identifier validity + duplicate indices; null when native is unavailable. */
    fun dbValidateIdentifiers(names: List<String>): Pair<List<Boolean>, List<Int>>? {
        if (!isNativeLoaded || names.isEmpty()) return null
        val report = runCatching { rustDbValidateIdentifiers(names) }.getOrNull() ?: return null
        if (report.valid.size != names.size) return null
        return report.valid to report.duplicateIndices.map { it.toInt() }
    }
    // KMK <--

    /** Indices kept by `distinctBy { url }`; null when native is unavailable. */
    fun dedupKeepIndices(urls: List<String>): List<Int>? {
        if (!isNativeLoaded || urls.isEmpty()) return null
        val result = runCatching { rustDedupKeepIndices(urls) }.getOrNull() ?: return null
        return result.map { it.toInt() }.takeIf { idx ->
            idx.all { it in urls.indices } && idx == idx.sorted() && idx.distinct() == idx
        }
    }

    /** New/removed chapter classification for one manga, one native call. */
    data class DedupDetection(
        val dbIndexBySource: List<Int>,
        val newIndices: List<Int>,
        val removedDbIndices: List<Int>,
    )

    fun dedupDetectNewChapters(sourceUrls: List<String>, dbUrls: List<String>): DedupDetection? {
        if (!isNativeLoaded || sourceUrls.isEmpty()) return null
        val result = runCatching { rustDedupDetectNewChapters(sourceUrls, dbUrls) }.getOrNull()
            ?: return null
        if (result.matches.size != sourceUrls.size) return null
        val dbIndexBySource = result.matches.map { it.dbIndex.toInt() }
        if (dbIndexBySource.any { it < -1 || it >= dbUrls.size }) return null
        return DedupDetection(
            dbIndexBySource = dbIndexBySource,
            newIndices = result.newIndices.map { it.toInt() },
            removedDbIndices = result.removedDbIndices.map { it.toInt() },
        )
    }

    /** Duplicate library manga groups: normalized title to row indices. */
    fun dedupDuplicateMangaGroups(entries: List<Pair<Long, String>>): List<Pair<String, List<Int>>>? {
        if (!isNativeLoaded || entries.size < 2) return null
        val input = entries.map { UniFfiDedupMangaEntry(id = it.first, title = it.second) }
        val result = runCatching { rustDedupDuplicateMangaGroups(input) }.getOrNull() ?: return null
        return result.map { it.normalizedTitle to it.indices.map { i -> i.toInt() } }
    }

    /** Colliding recognized chapter numbers: number to row indices. */
    fun dedupDuplicateChapterNumbers(numbers: List<Double>): List<Pair<Double, List<Int>>>? {
        if (!isNativeLoaded || numbers.size < 2) return null
        val result = runCatching { rustDedupDuplicateChapterNumbers(numbers) }.getOrNull()
            ?: return null
        return result.map { it.chapterNumber to it.indices.map { i -> i.toInt() } }
    }

    // KMK -->
    /** Chapter numbers for a whole source list in one native call; null = fallback. */
    fun sourceParseChapterNumbers(rows: List<Triple<String, String, Double?>>): List<Double>? {
        if (!isNativeLoaded || rows.isEmpty()) return null
        val input = rows.map {
            RustChapterNameRow(
                mangaTitle = it.first,
                chapterName = it.second,
                knownNumber = it.third ?: Double.NaN,
            )
        }
        val result = runCatching { rustSourceParseChapterNumbers(input) }.getOrNull() ?: return null
        return result.takeIf { it.size == rows.size }
    }
    // KMK <--

    private val fallbackQueue = FallbackQueue()
    private val HEX_CHARS = "0123456789abcdef".toCharArray()

    /** One settings row for [settingsNormalizeBatch]; kinds mirror `settings_rules.rs`. */
    data class SettingRow(val kind: Int, val intValue: Int = 0, val textValue: String = "")

    data class SettingResult(
        val intValue: Int,
        val textValue: String,
        val secondaryText: String,
        val error: String,
    )

    /**
     * Validates/normalizes a whole settings screen in one native call.
     * Null when native is unavailable; callers keep the Kotlin rules.
     */
    fun settingsNormalizeBatch(rows: List<SettingRow>): List<SettingResult>? {
        if (!isNativeLoaded || rows.isEmpty()) return null
        val inputs = rows.map { UniFfiSettingInput(it.kind, it.intValue, it.textValue) }
        val result = runCatching { rustSettingsNormalizeBatch(inputs) }.getOrNull() ?: return null
        if (result.size != rows.size) return null
        return result.map { SettingResult(it.intValue, it.textValue, it.secondaryText, it.error) }
    }

    /** Normalized chat URL when endpoint settings are complete; null = use Kotlin. */
    fun endpointChatUrl(base: String, model: String, key: String): String? {
        if (!isNativeLoaded) return null
        return runCatching { rustEndpointChatUrl(base, model, key) }.getOrNull()
    }

    // KMK -->
    /**
     * Decode sample-size/split plan for a whole page list in one crossing.
     * Kotlin fallback mirrors the legacy OCR sample loop exactly.
     */
    fun imageDecodePlansBatch(requests: List<RustImageDecodeRequest>): List<RustImageDecodePlan> {
        if (requests.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching {
                rustImageDecodePlansBatch(
                    requests.map {
                        UniFfiImageDecodePlanRequest(
                            srcWidth = it.srcWidth.coerceAtLeast(0).toUInt(),
                            srcHeight = it.srcHeight.coerceAtLeast(0).toUInt(),
                            targetWidth = it.targetWidth.coerceAtLeast(0).toUInt(),
                            targetHeight = it.targetHeight.coerceAtLeast(0).toUInt(),
                            maxDimension = it.maxDimension.coerceAtLeast(0).toUInt(),
                            splitWide = it.splitWide,
                            sidePadding = it.sidePadding.coerceAtLeast(0).toUInt(),
                        )
                    },
                ).map {
                    RustImageDecodePlan(
                        sampleSize = it.sampleSize.toInt(),
                        decodedWidth = it.decodedWidth.toInt(),
                        decodedHeight = it.decodedHeight.toInt(),
                        isWide = it.isWide,
                        firstRect = it.firstRect.map { v -> v.toInt() },
                        secondRect = it.secondRect.map { v -> v.toInt() },
                        estBytes = it.estBytes.toLong(),
                        valid = it.valid,
                    )
                }
            }.getOrNull()
            if (result != null && result.size == requests.size &&
                result.all { it.sampleSize > 0 && (it.sampleSize and (it.sampleSize - 1)) == 0 }
            ) {
                return result
            }
        }
        return requests.map { req ->
            if (req.srcWidth <= 0 || req.srcHeight <= 0) {
                RustImageDecodePlan(1, 0, 0, false, listOf(0, 0, 0, 0), listOf(0, 0, 0, 0), 0, false)
            } else {
                var sample = 1
                while (true) {
                    val next = sample * 2
                    val overTarget = (req.targetWidth > 0 && req.srcWidth / next >= req.targetWidth) ||
                        (req.targetHeight > 0 && req.srcHeight / next >= req.targetHeight)
                    val overCap = req.maxDimension > 0 &&
                        (req.srcWidth / sample > req.maxDimension || req.srcHeight / sample > req.maxDimension)
                    if (overTarget || overCap) sample = next else break
                }
                val dw = (req.srcWidth / sample).coerceAtLeast(1)
                val dh = (req.srcHeight / sample).coerceAtLeast(1)
                val wide = req.srcWidth > req.srcHeight
                val first: List<Int>
                val second: List<Int>
                if (req.splitWide && wide && dw >= 2) {
                    val half = dw / 2
                    first = listOf(0, 0, (half + req.sidePadding.coerceAtLeast(0)).coerceAtMost(dw), dh)
                    second = listOf(half, 0, dw - half, dh)
                } else {
                    first = listOf(0, 0, dw, dh)
                    second = listOf(0, 0, 0, 0)
                }
                RustImageDecodePlan(sample, dw, dh, wide, first, second, dw.toLong() * dh * 4, true)
            }
        }
    }

    /**
     * Prefetch order for several candidate pools in one crossing: missing
     * before error, forward before backward, nearer first. Kotlin fallback
     * applies the same ordering and budget rules.
     */
    fun imagePrefetchPriorityBatch(
        batches: List<List<RustImagePrefetchCandidate>>,
        maxCounts: List<Int>,
        budgets: List<Long>,
    ): List<List<Int>> {
        if (batches.isEmpty()) return emptyList()
        if (isNativeLoaded) {
            val result = runCatching {
                rustImagePrefetchPriorityBatch(
                    batches.map { pool ->
                        pool.map {
                            UniFfiImagePrefetchCandidate(
                                index = it.index.coerceAtLeast(0).toUInt(),
                                distance = it.distance,
                                state = it.state.coerceAtLeast(0).toUInt(),
                                estBytes = it.estBytes.coerceAtLeast(0).toULong(),
                            )
                        }
                    },
                    maxCounts.map { it.coerceAtLeast(0).toUInt() },
                    budgets.map { it.coerceAtLeast(0).toULong() },
                ).map { order -> order.map { it.toInt() } }
            }.getOrNull()
            if (result != null && result.size == batches.size &&
                result.zip(batches).all { (order, pool) ->
                    order.distinct().size == order.size &&
                        order.all { idx -> pool.any { it.index == idx } }
                }
            ) {
                return result
            }
        }
        return batches.mapIndexed { i, pool ->
            val maxCount = maxCounts.getOrElse(i) { 0 }
            val budget = budgets.getOrElse(i) { 0L }
            val sorted = pool
                .filter { it.distance != 0 && (it.state == 2 || it.state == 3) }
                .sortedWith(
                    compareBy<RustImagePrefetchCandidate> { it.state }
                        .thenBy { it.distance < 0 }
                        .thenBy { kotlin.math.abs(it.distance) }
                        .thenBy { it.index },
                )
            val out = mutableListOf<Int>()
            var spent = 0L
            for (c in sorted) {
                if (maxCount > 0 && out.size >= maxCount) break
                if (budget > 0 && out.isNotEmpty() && spent + c.estBytes > budget) continue
                spent += c.estBytes
                out += c.index
            }
            out
        }
    }
    // KMK <--

    // KMK Wave 4 -->
    /** ComicInfo.xml fields mirrored from the Rust `ComicInfoData` record. */
    data class RustComicInfo(
        val title: String? = null,
        val series: String? = null,
        val number: String? = null,
        val summary: String? = null,
        val writer: String? = null,
        val penciller: String? = null,
        val inker: String? = null,
        val colorist: String? = null,
        val letterer: String? = null,
        val coverArtist: String? = null,
        val translator: String? = null,
        val genre: String? = null,
        val tags: String? = null,
        val web: String? = null,
        val publishingStatus: String? = null,
        val categories: String? = null,
        val source: String? = null,
        val padding: String? = null,
    )

    /** Serializes ComicInfo.xml in Rust; null when native is unavailable. */
    fun comicInfoSerializeXml(info: RustComicInfo): String? {
        if (!isNativeLoaded) return null
        return runCatching {
            rustComicinfoSerializeXml(
                UniFfiComicInfoData(
                    title = info.title,
                    series = info.series,
                    number = info.number,
                    summary = info.summary,
                    writer = info.writer,
                    penciller = info.penciller,
                    inker = info.inker,
                    colorist = info.colorist,
                    letterer = info.letterer,
                    coverArtist = info.coverArtist,
                    translator = info.translator,
                    genre = info.genre,
                    tags = info.tags,
                    web = info.web,
                    publishingStatus = info.publishingStatus,
                    categories = info.categories,
                    source = info.source,
                    padding = info.padding,
                ),
            )
        }.getOrNull()?.takeIf { it.isNotBlank() }
    }

    /** Flattened manga metadata patch parsed from ComicInfo.xml in Rust. */
    data class RustComicInfoPatch(
        val title: String?,
        val author: String?,
        val artist: String?,
        val description: String?,
        val genre: String?,
        val status: Int,
    )

    /** Parses ComicInfo.xml documents into manga patches in one native call. */
    fun comicInfoParsePatchesBatch(xmls: List<String>): List<RustComicInfoPatch>? {
        if (!isNativeLoaded || xmls.isEmpty()) return null
        val result = runCatching { rustComicinfoParsePatchesBatch(xmls) }.getOrNull() ?: return null
        if (result.size != xmls.size) return null
        return result.map {
            RustComicInfoPatch(it.title, it.author, it.artist, it.description, it.genre, it.status)
        }
    }

    /** EPUB OPF metadata mirrored from the Rust `EpubMetadata` record. */
    data class RustEpubMetadata(
        val title: String?,
        val author: String?,
        val publisher: String?,
        val description: String?,
        val scanlator: String?,
        val dateRaw: String?,
        val dateUploadMs: Long?,
        val imagePaths: List<String>,
    )

    /** Parses EPUB metadata + ordered image paths in Rust; null on failure. */
    fun epubParseMetadata(bytes: ByteArray): RustEpubMetadata? {
        if (!isNativeLoaded || bytes.isEmpty()) return null
        val meta: UniFfiEpubMetadata =
            runCatching { rustEpubParseBytes(bytes) }.getOrNull() ?: return null
        return RustEpubMetadata(
            title = meta.title,
            author = meta.author,
            publisher = meta.publisher,
            description = meta.description,
            scanlator = meta.scanlator,
            dateRaw = meta.dateRaw,
            dateUploadMs = meta.dateUploadMs,
            imagePaths = meta.imagePaths,
        )
    }
    // KMK Wave 4 <--

    // KMK full100-wasm -->
    /** Run one JSON request against a WASM source module; null if native absent. */
    fun wasmSourceCall(moduleBytes: ByteArray, requestJson: String): String? {
        if (!isNativeLoaded || moduleBytes.isEmpty()) return null
        return runCatching { rustWasmSourceCall(moduleBytes, requestJson) }.getOrNull()
    }

    /** Manifest JSON of a WASM source module; null if native absent. */
    fun wasmSourceManifest(moduleBytes: ByteArray): String? {
        if (!isNativeLoaded || moduleBytes.isEmpty()) return null
        return runCatching { rustWasmSourceManifest(moduleBytes) }.getOrNull()
    }
    // KMK full100-wasm <--

    // KMK --> webview sector
    /**
     * Rust HTTP client attempt before WebView: returns Set-Cookie values when
     * the Rust fetch reached the page without a browser challenge, null when
     * Kotlin must fall back to WebView (interactive login / real challenge).
     */
    // KMK --> webview-2 sector: persisted two-way cookie jar + POST + login
    @Volatile
    private var webCookieJarJson: String = ""

    @Volatile
    private var webCookieJarFile: java.io.File? = null

    /** Load the persisted Rust cookie jar (app filesDir) once at startup. */
    fun initWebCookieJar(filePath: String) {
        val file = java.io.File(filePath)
        webCookieJarFile = file
        webCookieJarJson = runCatching {
            if (file.exists()) file.readText() else ""
        }.getOrDefault("")
    }

    private fun persistWebCookieJar() {
        val file = webCookieJarFile ?: return
        runCatching {
            file.parentFile?.mkdirs()
            file.writeText(webCookieJarJson)
        }
    }

    /** Android -> Rust sync: merge a WebView/OkHttp Cookie header into the jar. */
    fun webImportAndroidCookies(url: String, cookieHeader: String) {
        if (!isNativeLoaded || cookieHeader.isBlank()) return
        webCookieJarJson = runCatching {
            rustWebCookieJarImport(webCookieJarJson, url, cookieHeader)
        }.getOrDefault(webCookieJarJson)
        persistWebCookieJar()
    }

    /** Rust -> Android sync: Set-Cookie lines for [url] from the jar. */
    fun webExportCookies(url: String): List<String> {
        if (!isNativeLoaded) return emptyList()
        return runCatching { rustWebCookieJarExport(webCookieJarJson, url) }.getOrDefault(emptyList())
    }

    fun webFetchCookies(url: String, userAgent: String, androidCookieHeader: String = ""): List<String>? {
        if (!isNativeLoaded) return null
        webImportAndroidCookies(url, androidCookieHeader)
        val result = runCatching { rustWebFetch(url, userAgent, webCookieJarJson) }.getOrNull() ?: return null
        webCookieJarJson = result.cookiesJson
        persistWebCookieJar()
        if (result.challenge != 0 || result.status !in 200..399) return null
        return webExportCookies(result.finalUrl).ifEmpty { result.setCookies }
    }

    /** POST (form/JSON) on the Rust path; null when Kotlin must fall back. */
    fun webPostCookies(
        url: String,
        userAgent: String,
        body: ByteArray,
        contentType: String,
        androidCookieHeader: String = "",
    ): List<String>? {
        if (!isNativeLoaded) return null
        webImportAndroidCookies(url, androidCookieHeader)
        val result = runCatching {
            rustWebRequest("POST", url, userAgent, "", body, contentType, webCookieJarJson)
        }.getOrNull() ?: return null
        webCookieJarJson = result.cookiesJson
        persistWebCookieJar()
        if (result.challenge != 0 || result.status !in 200..399) return null
        return webExportCookies(result.finalUrl).ifEmpty { result.setCookies }
    }

    data class RustWebLogin(val success: Boolean, val setCookies: List<String>, val challenge: Int)

    /**
     * Interactive login on the Rust path. Credentials are used for this call
     * only, never stored. Null (or success=false with challenge != 0) means
     * open WebView: Turnstile/WebAuthn/OAuth consent need a real browser.
     */
    fun webLogin(url: String, userAgent: String, username: String, password: String): RustWebLogin? {
        if (!isNativeLoaded) return null
        val result = runCatching {
            rustWebLogin(url, userAgent, username, password, webCookieJarJson)
        }.getOrNull() ?: return null
        webCookieJarJson = result.cookiesJson
        persistWebCookieJar()
        return RustWebLogin(
            success = result.success,
            setCookies = webExportCookies(result.finalUrl).ifEmpty { result.setCookies },
            challenge = result.challenge,
        )
    }
    // KMK <-- webview-2 sector

    /** Light JS decoder script in the embedded Rust Boa engine; null on failure. */
    fun webEvalJs(script: String): String? {
        if (!isNativeLoaded) return null
        return runCatching { rustWebEvalJs(script) }.getOrNull()?.takeIf { it.isNotEmpty() }
    }
    // KMK <-- webview sector

    // KMK -->
    /** Mirrors `clamp_batch_limit` in `rust-core/src/uniffi_api.rs`. */
    private const val MAX_BATCH_LIMIT = 64
}
