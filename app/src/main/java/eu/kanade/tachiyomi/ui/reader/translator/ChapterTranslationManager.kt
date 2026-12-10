package eu.kanade.tachiyomi.ui.reader.translator

import android.content.Context
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustTranslationJob
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.ui.reader.model.ReaderChapter
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import java.util.concurrent.ConcurrentHashMap

/**
 * Coordinates per-chapter non-destructive translation in the background.
 *
 * Uses [RustCoreBridge] for BLAKE3/SHA-256 page-hash cache keys, priority queue ordering
 * (current page first, then forward prefetch pages), and bubble candidate detection.
 */
class ChapterTranslationManager(
    context: Context,
    httpClient: OkHttpClient,
    private val preferences: TranslationPreferences,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val cacheStore = TranslationCacheStore(context)
    private val ocrEngine = PageOcrEngine()
    private val translator = OpenAiCompatibleTranslator(httpClient, preferences)

    private val _status = MutableStateFlow(
        ChapterTranslationStatus(
            targetLanguage = preferences.targetLanguage.get(),
        ),
    )
    val status: StateFlow<ChapterTranslationStatus> = _status.asStateFlow()

    private val _pageResults = MutableStateFlow<Map<Int, PageTranslationResult>>(emptyMap())
    val pageResults: StateFlow<Map<Int, PageTranslationResult>> = _pageResults.asStateFlow()

    private val pageLookup = ConcurrentHashMap<Int, ReaderPage>()
    private var activeChapter: ReaderChapter? = null
    private var activeChapterId: Long = -1L
    private var currentPageIndex: Int = 0
    private var workerJobs: List<Job> = emptyList()

    fun setChapter(chapter: ReaderChapter?, currentPageIdx: Int = 0) {
        val newId = chapter?.chapter?.id ?: -1L
        if (newId == activeChapterId && activeChapter != null) {
            reprioritize(currentPageIdx)
            return
        }

        stopWorkersAndCancelQueue()
        activeChapter = chapter
        activeChapterId = newId
        currentPageIndex = currentPageIdx.coerceAtLeast(0)
        pageLookup.clear()
        _pageResults.value = emptyMap()

        chapter?.pages?.forEach { p ->
            pageLookup[p.index] = p
        }

        _status.update {
            it.copy(
                chapterId = newId,
                enabled = false,
                overlaysVisible = true,
                totalPages = chapter?.pages?.size ?: 0,
                completedPages = 0,
                failedPages = 0,
                pendingPages = 0,
                isProcessing = false,
                lastError = null,
            )
        }
    }

    fun toggleChapterTranslation(currentPageIdx: Int) {
        val nextEnabled = !_status.value.enabled
        currentPageIndex = currentPageIdx.coerceAtLeast(0)
        _status.update { it.copy(enabled = nextEnabled, lastError = null) }

        if (nextEnabled) {
            startOrResumeChapter(currentPageIndex)
        } else {
            stopWorkersAndCancelQueue()
            _status.update { it.copy(isProcessing = false) }
        }
    }

    fun toggleOverlaysVisible() {
        _status.update { it.copy(overlaysVisible = !it.overlaysVisible) }
    }

    fun cycleTargetLanguage(currentPageIdx: Int) {
        val next = when (_status.value.targetLanguage) {
            TranslationTargetLanguage.INDONESIAN -> TranslationTargetLanguage.ENGLISH
            TranslationTargetLanguage.ENGLISH -> TranslationTargetLanguage.INDONESIAN
        }
        preferences.targetLanguage.set(next)
        _status.update { it.copy(targetLanguage = next, lastError = null) }
        if (_status.value.enabled) {
            _pageResults.value = emptyMap()
            stopWorkersAndCancelQueue()
            startOrResumeChapter(currentPageIdx)
        }
    }

    fun reprioritize(pageIdx: Int) {
        currentPageIndex = pageIdx.coerceAtLeast(0)
        val cid = activeChapterId
        if (cid <= 0L || !_status.value.enabled) return
        RustCoreBridge.reprioritizeChapter(cid, currentPageIndex)

        if (!preferences.autoPrefetchChapter.get()) {
            enqueueSinglePageIfNeeded(cid, currentPageIndex)
        }
    }

    fun clearCache() {
        cacheStore.clearAll()
        _pageResults.value = emptyMap()
    }

    fun dispose() {
        stopWorkersAndCancelQueue()
        scope.cancel()
    }

    private fun startOrResumeChapter(startPageIdx: Int) {
        val chapter = activeChapter ?: return
        val cid = chapter.chapter.id ?: return
        val pages = chapter.pages.orEmpty()
        if (pages.isEmpty()) return

        pages.forEach { pageLookup[it.index] = it }

        if (!translator.isConfigured()) {
            _status.update {
                it.copy(
                    isProcessing = false,
                    lastError = "Isi Base URL, Model, & API Key di Settings -> Auto-Translate terlebih dahulu.",
                )
            }
            return
        }

        val targetLang = _status.value.targetLanguage
        val modelId = preferences.apiModel.get().ifBlank { "default" }
        val prefetchAll = preferences.autoPrefetchChapter.get()

        val jobs = if (prefetchAll) {
            pages.map { page ->
                RustTranslationJob(
                    job_id = "tr-$cid-${page.index}-${targetLang.code}",
                    chapter_id = cid,
                    page_index = page.index,
                    cache_key = "${targetLang.code}:$modelId",
                    priority = if (page.index == startPageIdx) 10_000 else 100,
                )
            }
        } else {
            listOfNotNull(pages.getOrNull(startPageIdx)).map { page ->
                RustTranslationJob(
                    job_id = "tr-$cid-${page.index}-${targetLang.code}",
                    chapter_id = cid,
                    page_index = page.index,
                    cache_key = "${targetLang.code}:$modelId",
                    priority = 10_000,
                )
            }
        }

        RustCoreBridge.enqueueChapter(cid, jobs)
        RustCoreBridge.reprioritizeChapter(cid, startPageIdx)
        refreshProgressFromRust(cid)
        launchWorkersIfNeeded(cid)
    }

    private fun enqueueSinglePageIfNeeded(cid: Long, pageIdx: Int) {
        val page = pageLookup[pageIdx] ?: return
        if (_pageResults.value.containsKey(pageIdx)) return
        val targetLang = _status.value.targetLanguage
        val modelId = preferences.apiModel.get().ifBlank { "default" }
        RustCoreBridge.enqueueChapter(
            cid,
            listOf(
                RustTranslationJob(
                    job_id = "tr-$cid-$pageIdx-${targetLang.code}",
                    chapter_id = cid,
                    page_index = pageIdx,
                    cache_key = "${targetLang.code}:$modelId",
                    priority = 10_000,
                ),
            ),
        )
        refreshProgressFromRust(cid)
        launchWorkersIfNeeded(cid)
    }

    private fun launchWorkersIfNeeded(expectedChapterId: Long) {
        if (workerJobs.any { it.isActive }) return
        _status.update { it.copy(isProcessing = true) }

        workerJobs = List(2) {
            scope.launch {
                while (_status.value.enabled && activeChapterId == expectedChapterId) {
                    val job = RustCoreBridge.nextJob() ?: break
                    if (job.chapter_id != expectedChapterId) {
                        RustCoreBridge.markDone(job.chapter_id, job.job_id, success = false)
                        continue
                    }

                    val success = runCatching {
                        processPageJob(job)
                    }.onFailure { err ->
                        if (err is CancellationException) throw err
                        _status.update { st ->
                            st.copy(lastError = err.message ?: "Gagal menerjemahkan halaman ${job.page_index + 1}")
                        }
                    }.isSuccess

                    RustCoreBridge.markDone(job.chapter_id, job.job_id, success)
                    refreshProgressFromRust(expectedChapterId)
                }

                if (activeChapterId == expectedChapterId) {
                    val prog = RustCoreBridge.progress(expectedChapterId)
                    if (prog.pending == 0) {
                        _status.update { it.copy(isProcessing = false) }
                    }
                }
            }
        }
    }

    private suspend fun processPageJob(job: RustTranslationJob) {
        val page = pageLookup[job.page_index] ?: return

        // Wait briefly if page image is still downloading into chapter cache.
        var attempts = 0
        while (page.stream == null && attempts < 20) {
            if (page.status is Page.State.Error) return
            delay(250)
            attempts++
        }
        val streamProvider = page.stream ?: return
        val bytes = streamProvider().use { it.readBytes() }
        if (bytes.isEmpty()) return

        val pageHash = RustCoreBridge.hashPageBytes(bytes)
        val targetLang = _status.value.targetLanguage
        val modelId = preferences.apiModel.get().trim().ifBlank { "default" }
        val ocrMode = preferences.ocrMode.get()
        val cacheKey = RustCoreBridge.translationCacheKey(
            pageHash = pageHash,
            targetLang = targetLang.code,
            modelId = "$modelId:${ocrMode.name}",
            promptVersion = 1,
        )

        cacheStore.get(cacheKey)?.let { cached ->
            _pageResults.update { it + (job.page_index to cached) }
            return
        }

        val (ocrEngineName, bubbles) = if (
            ocrMode == OcrMode.CLOUD_VISION && preferences.allowSendRawImagesToCloud.get()
        ) {
            "cloud-vision" to translator.translatePageViaCloudVision(bytes, targetLang)
        } else {
            val (engine, regions) = ocrEngine.extractRegionsOnDevice(
                imageBytes = bytes,
                rtlReadingOrder = preferences.readingOrderRtl.get(),
            )
            engine to translator.translateOcrRegions(regions, targetLang)
        }

        val result = PageTranslationResult(
            chapterId = job.chapter_id,
            pageIndex = job.page_index,
            pageHash = pageHash,
            cacheKey = cacheKey,
            targetLang = targetLang.code,
            modelId = modelId,
            bubbles = bubbles,
            ocrEngine = ocrEngineName,
            createdAtEpochMs = System.currentTimeMillis(),
        )

        cacheStore.put(result)
        _pageResults.update { it + (job.page_index to result) }
    }

    private fun refreshProgressFromRust(chapterId: Long) {
        val p = RustCoreBridge.progress(chapterId)
        _status.update {
            it.copy(
                totalPages = maxOf(it.totalPages, p.total),
                completedPages = p.completed,
                failedPages = p.failed,
                pendingPages = p.pending,
                isProcessing = p.pending > 0 && it.enabled,
            )
        }
    }

    private fun stopWorkersAndCancelQueue() {
        workerJobs.forEach { it.cancel() }
        workerJobs = emptyList()
        if (activeChapterId > 0L) {
            RustCoreBridge.cancelChapter(activeChapterId)
        }
    }
}
