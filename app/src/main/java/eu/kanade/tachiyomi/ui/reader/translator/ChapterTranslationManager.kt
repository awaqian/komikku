package eu.kanade.tachiyomi.ui.reader.translator

import android.content.Context
import eu.kanade.tachiyomi.core.rust.RustChapterProgress
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustJobOutcome
import eu.kanade.tachiyomi.core.rust.RustTranslationJob
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.ui.reader.loader.HttpPageLoader
import eu.kanade.tachiyomi.ui.reader.model.ReaderChapter
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong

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
    // KMK -->
    private val ocrEngine = PageOcrEngine(File(context.filesDir, "onnx-ocr"))
    // KMK <--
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
    private val chapterGeneration = AtomicLong(0L)
    private var activeChapter: ReaderChapter? = null
    private var activeChapterId: Long = -1L
    private var currentPageIndex: Int = 0
    private var workerJobs: List<Job> = emptyList()

    fun setChapter(chapter: ReaderChapter?, currentPageIdx: Int = 0) {
        val newId = chapter?.chapter?.id ?: -1L
        if (newId == activeChapterId && activeChapter != null) {
            chapter?.pages?.forEach { p -> pageLookup[p.index] = p }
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

    fun dismissError() {
        _status.update { it.copy(lastError = null) }
    }

    fun retryFailedPages(currentPageIdx: Int) {
        currentPageIndex = currentPageIdx.coerceAtLeast(0)
        if (!_status.value.enabled) {
            _status.update { it.copy(enabled = true, lastError = null) }
        } else {
            _status.update { it.copy(lastError = null) }
        }
        stopWorkersAndCancelQueue()
        startOrResumeChapter(currentPageIndex, skipCachedPages = true)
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

    // KMK -->
    private fun currentModeTag(): String {
        val rtlTag = if (preferences.readingOrderRtl.get()) "rtl" else "ltr"
        return "on-device-$rtlTag"
    }
    // KMK <--

    private fun startOrResumeChapter(startPageIdx: Int, skipCachedPages: Boolean = false) {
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
        val modelId = preferences.apiModel.get().trim().ifBlank { "default" }
        val modeTag = currentModeTag()
        val jobKeySuffix = "${targetLang.code}:$modelId:$modeTag"
        val prefetchAll = preferences.autoPrefetchChapter.get()
        val existingResults = _pageResults.value

        val candidatePages = if (prefetchAll) {
            pages
        } else {
            listOfNotNull(pages.getOrNull(startPageIdx))
        }.filter { page ->
            !skipCachedPages || !existingResults.containsKey(page.index)
        }

        val jobs = candidatePages.map { page ->
            RustTranslationJob(
                job_id = "tr-$cid-${page.index}-$jobKeySuffix",
                chapter_id = cid,
                page_index = page.index,
                cache_key = jobKeySuffix,
                priority = if (page.index == startPageIdx) 10_000 else 100,
            )
        }

        val generation = chapterGeneration.get()
        RustCoreBridge.enqueueChapter(cid, jobs)
        RustCoreBridge.reprioritizeChapter(cid, startPageIdx)
        refreshProgressFromRust(cid, generation)
        if (jobs.isNotEmpty()) {
            launchWorkersIfNeeded(cid, generation)
        }
    }

    private fun enqueueSinglePageIfNeeded(cid: Long, pageIdx: Int) {
        pageLookup[pageIdx] ?: return
        if (_pageResults.value.containsKey(pageIdx)) return
        val targetLang = _status.value.targetLanguage
        val modelId = preferences.apiModel.get().trim().ifBlank { "default" }
        val modeTag = currentModeTag()
        val jobKeySuffix = "${targetLang.code}:$modelId:$modeTag"
        val generation = chapterGeneration.get()
        RustCoreBridge.enqueueChapter(
            cid,
            listOf(
                RustTranslationJob(
                    job_id = "tr-$cid-$pageIdx-$jobKeySuffix",
                    chapter_id = cid,
                    page_index = pageIdx,
                    cache_key = jobKeySuffix,
                    priority = 10_000,
                ),
            ),
        )
        refreshProgressFromRust(cid, generation)
        launchWorkersIfNeeded(cid, generation)
    }

    private fun launchWorkersIfNeeded(expectedChapterId: Long, expectedGeneration: Long) {
        if (workerJobs.any { it.isActive }) return
        _status.update { it.copy(isProcessing = true) }

        workerJobs = List(2) {
            scope.launch {
                // KMK -->
                // Batch queue wiring: first hand-out via queue_next_jobs,
                // every later round via queue_tick (mark-done + progress
                // snapshot + next job in one crossing). The bridge falls
                // back to the Kotlin queue when native is absent.
                var pendingDone: RustJobOutcome? = null
                var firstHandout = true
                while (
                    _status.value.enabled &&
                    activeChapterId == expectedChapterId &&
                    chapterGeneration.get() == expectedGeneration
                ) {
                    val job = if (firstHandout) {
                        firstHandout = false
                        RustCoreBridge.queueNextJobs(1).firstOrNull()
                    } else {
                        val tick = RustCoreBridge.tickQueue(
                            done = listOfNotNull(pendingDone),
                            nextLimit = 1,
                            progressChapters = listOf(expectedChapterId),
                        )
                        pendingDone = null
                        tick.progress[expectedChapterId]?.let { applyProgress(it, expectedGeneration) }
                        tick.jobs.firstOrNull()
                    } ?: break
                    if (job.chapter_id != expectedChapterId || chapterGeneration.get() != expectedGeneration) {
                        pendingDone = RustJobOutcome(job.chapter_id, job.job_id, success = false)
                        continue
                    }
                    // KMK <--

                    val success = runCatching {
                        processPageJob(job, expectedGeneration)
                    }.onFailure { err ->
                        if (err is CancellationException) throw err
                        if (chapterGeneration.get() == expectedGeneration && activeChapterId == expectedChapterId) {
                            _status.update { st ->
                                st.copy(lastError = err.message ?: "Gagal menerjemahkan halaman ${job.page_index + 1}")
                            }
                        }
                    }.getOrDefault(false)

                    // KMK -->
                    if (chapterGeneration.get() == expectedGeneration && activeChapterId == expectedChapterId) {
                        pendingDone = RustJobOutcome(job.chapter_id, job.job_id, success)
                    }
                }
                // Flush a finished job the loop never ticked (queue_mark_done_batch).
                pendingDone?.let { done ->
                    // Stale-chapter outcomes always report (as the old loop
                    // did); own-chapter ones only in the same generation.
                    if (done.chapter_id != expectedChapterId ||
                        (chapterGeneration.get() == expectedGeneration && activeChapterId == expectedChapterId)
                    ) {
                        RustCoreBridge.queueMarkDoneBatch(listOf(done))
                    }
                }

                if (activeChapterId == expectedChapterId && chapterGeneration.get() == expectedGeneration) {
                    val prog = RustCoreBridge.queueProgressBatch(listOf(expectedChapterId))[expectedChapterId]
                    if (prog?.pending == 0) {
                        _status.update { it.copy(isProcessing = false) }
                    }
                }
                // KMK <--
            }
        }
    }

    private suspend fun processPageJob(job: RustTranslationJob, expectedGeneration: Long): Boolean {
        currentCoroutineContext().ensureActive()
        if (chapterGeneration.get() != expectedGeneration) return false
        val page = pageLookup[job.page_index] ?: return false

        // Nudge HttpPageLoader if this upcoming page hasn't started loading into chapter cache yet.
        if (page.stream == null && page.status == Page.State.Queue) {
            (activeChapter?.pageLoader as? HttpPageLoader)?.let { loader ->
                loader.boostPage(page)
                loader.prefetchChapterPages(page.index + 1, 3)
            }
        }

        // Wait briefly if page image is still downloading into chapter cache.
        // Adaptive polling: the first polls are fast so a page that lands within a few ms is picked up
        // immediately, while the interval backs off to PageWaitPolling.MAX_DELAY_MS so a stalled page
        // costs no CPU. The overall budget stays PageWaitPolling.TIMEOUT_MS.
        val waitDeadlineNanos = System.nanoTime() + PageWaitPolling.TIMEOUT_MS * 1_000_000L
        var pollDelayMs = PageWaitPolling.INITIAL_DELAY_MS
        while (page.stream == null) {
            currentCoroutineContext().ensureActive()
            if (chapterGeneration.get() != expectedGeneration) return false
            if (page.status is Page.State.Error) {
                throw IllegalStateException("Halaman ${job.page_index + 1} gagal dimuat")
            }
            if (System.nanoTime() >= waitDeadlineNanos) break
            delay(pollDelayMs)
            pollDelayMs = PageWaitPolling.nextDelay(pollDelayMs)
        }
        val streamProvider = page.stream
            ?: throw IllegalStateException("Timeout menunggu gambar halaman ${job.page_index + 1}")
        val bytes = streamProvider().use { it.readBytes() }
        if (bytes.isEmpty()) return false

        currentCoroutineContext().ensureActive()
        if (chapterGeneration.get() != expectedGeneration) return false

        val targetLang = _status.value.targetLanguage
        val modelId = preferences.apiModel.get().trim().ifBlank { "default" }
        val rtlOrder = preferences.readingOrderRtl.get()
        val modeTag = "on-device-${if (rtlOrder) "rtl" else "ltr"}"

        // KMK -->
        // Hash + cache key in one prepare_page_keys_batch crossing (built on
        // page_hashes_batch + cache_keys_batch in Rust); Kotlin fallback in
        // the bridge when native is absent.
        val pageKey = RustCoreBridge.pageKey(
            pageIndex = job.page_index,
            bytes = bytes,
            targetLang = targetLang.code,
            modelId = "$modelId:$modeTag",
            promptVersion = 2,
        )
        val pageHash = pageKey.page_hash
        val cacheKey = pageKey.cache_key
        // KMK <--

        cacheStore.get(cacheKey)?.let { cached ->
            if (chapterGeneration.get() == expectedGeneration) {
                _pageResults.update { it + (job.page_index to cached) }
            }
            return true
        }

        // KMK -->
        // Single path: on-device OCR (ML Kit + Rust bubble detection), only OCR text is sent.
        val (ocrEngineName, bubbles) = run {
            val (engine, regions) = ocrEngine.extractRegionsOnDevice(
                imageBytes = bytes,
                rtlReadingOrder = rtlOrder,
                pageIndex = job.page_index,
            )
            engine to translator.translateOcrRegions(regions, targetLang)
        }
        // KMK <--

        currentCoroutineContext().ensureActive()
        if (chapterGeneration.get() != expectedGeneration) return false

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
        if (chapterGeneration.get() == expectedGeneration) {
            _pageResults.update { it + (job.page_index to result) }
        }
        return true
    }

    private fun refreshProgressFromRust(chapterId: Long, expectedGeneration: Long) {
        if (chapterGeneration.get() != expectedGeneration || activeChapterId != chapterId) return
        // KMK -->
        val p = RustCoreBridge.queueProgressBatch(listOf(chapterId))[chapterId] ?: return
        applyProgress(p, expectedGeneration)
    }

    private fun applyProgress(p: RustChapterProgress, expectedGeneration: Long) {
        if (chapterGeneration.get() != expectedGeneration || activeChapterId != p.chapter_id) return
        // KMK <--
        val total = maxOf(activeChapter?.pages?.size ?: 0, p.total)
        val completed = maxOf(p.completed, _pageResults.value.size).coerceAtMost(total)
        _status.update {
            it.copy(
                totalPages = total,
                completedPages = completed,
                failedPages = p.failed,
                pendingPages = p.pending,
                isProcessing = p.pending > 0 && it.enabled,
            )
        }
    }

    private fun stopWorkersAndCancelQueue() {
        chapterGeneration.incrementAndGet()
        workerJobs.forEach { it.cancel() }
        workerJobs = emptyList()
        if (activeChapterId > 0L) {
            RustCoreBridge.cancelChapter(activeChapterId)
        }
    }
}
