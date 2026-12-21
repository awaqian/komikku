package eu.kanade.tachiyomi.ui.reader.loader

import eu.kanade.domain.source.service.SourcePreferences
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustPrefetchRequest
import eu.kanade.tachiyomi.data.cache.ChapterCache
import eu.kanade.tachiyomi.data.database.models.toDomainChapter
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.online.HttpSource
import eu.kanade.tachiyomi.ui.reader.model.ReaderChapter
import eu.kanade.tachiyomi.ui.reader.model.ReaderPage
import eu.kanade.tachiyomi.ui.reader.setting.ReaderPreferences
import exh.source.isEhBasedSource
import exh.util.DataSaver
import exh.util.DataSaver.Companion.getImage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.DelicateCoroutinesApi
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.runInterruptible
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import tachiyomi.core.common.util.lang.launchIO
import tachiyomi.core.common.util.lang.withIOContext
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.PriorityBlockingQueue
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.min

/**
 * Loader used to load chapters from an online source.
 */
@OptIn(DelicateCoroutinesApi::class)
internal class HttpPageLoader(
    private val chapter: ReaderChapter,
    private val source: HttpSource,
    private val chapterCache: ChapterCache = Injekt.get(),
    // SY -->
    private val readerPreferences: ReaderPreferences = Injekt.get(),
    sourcePreferences: SourcePreferences = Injekt.get(),
    // SY <--
) : PageLoader() {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /**
     * A queue used to manage requests one by one while allowing priorities.
     */
    private val queue = PriorityBlockingQueue<PriorityPage>()

    // KMK -->
    /**
     * The queued entry per page index, so a page already queued is not offered again (a retried
     * or prefetched page used to sit in the queue twice and load as a no-op the second time).
     * A higher-priority offer replaces the queued entry instead of stacking on it.
     */
    private val queuedEntries = ConcurrentHashMap<Int, PriorityPage>()

    /**
     * Offers [page] unless an entry of the same or higher priority is already queued for it.
     * Returns the entry now representing the page in the queue.
     */
    private fun offerPage(page: ReaderPage, priority: Int): PriorityPage {
        var effective: PriorityPage? = null
        queuedEntries.compute(page.index) { _, existing ->
            if (existing != null && existing.priority >= priority) {
                // KMK -->
                existing.holders.incrementAndGet()
                // KMK <--
                effective = existing
                return@compute existing
            }
            if (existing != null) queue.remove(existing)
            // KMK -->
            // An upgrade shares the replaced entry's holder count, so a holder of the old entry
            // cancelling cannot drop the upgraded entry another subscription still waits on.
            val entry = PriorityPage(page, priority, existing?.holders ?: AtomicInteger(0))
            entry.holders.incrementAndGet()
            // KMK <--
            queue.offer(entry)
            effective = entry
            entry
        }
        return effective!!
    }

    /**
     * Takes the next entry and forgets it, so the page can be offered again while it loads.
     */
    private fun takeQueued(): PriorityPage {
        val entry = queue.take()
        queuedEntries.remove(entry.page.index, entry)
        return entry
    }
    // KMK <--

    private val preloadSize = /* SY --> */ readerPreferences.preloadSize.get() // SY <--

    // SY -->
    private val dataSaver = DataSaver(source, sourcePreferences)
    // SY <--

    // KMK -->
    /**
     * The reader threads setting, at least 1: the setting offers 0, which would start no queue worker, so no page
     * would ever load.
     */
    private val readerThreads = readerPreferences.readerThreads.get().coerceAtLeast(1)

    /**
     * One lock per page index, so a page is never loaded twice at once. Two loads of one page would write the same
     * cache entry, and the one that can't get the entry's editor marks the page ready on the old image.
     */
    private val pageLocks = ConcurrentHashMap<Int, Mutex>()

    /**
     * Caps the loads running at once at the reader threads setting, retries loaded outside the queue included.
     */
    private val loadPermits = Semaphore(readerThreads)
    // KMK <--

    init {
        // EXH -->
        repeat(/* KMK --> */ readerThreads /* KMK <-- */) {
            // EXH <--
            scope.launchIO {
                flow {
                    while (true) {
                        // KMK -->
                        emit(runInterruptible { takeQueued() })
                        // KMK <--
                    }
                }
                    .filter {
                        it.page.status == Page.State.Queue /* KMK --> */ || it.priority == PriorityPage.RETRY // KMK <--
                    }
                    .collect {
                        // KMK -->
                        loadPageExclusively(
                            page = it.page,
                            force = it.priority == PriorityPage.RETRY,
                            // A retry marks its page as loading, so that every other entry for the page skips it
                            onlyIfQueued = it.priority != PriorityPage.RETRY,
                        )
                        // KMK <--
                    }
            }
            // EXH -->
        }
        // EXH <--
    }

    override var isLocal: Boolean = false

    /**
     * Returns the page list for a chapter. It tries to return the page list from the local cache,
     * otherwise fallbacks to network.
     */
    override suspend fun getPages(): List<ReaderPage> {
        val pages = try {
            chapterCache.getPageListFromCache(chapter.chapter.toDomainChapter()!!)
        } catch (e: Throwable) {
            if (e is CancellationException) {
                throw e
            }
            source.getPageList(chapter.chapter)
        }
        // SY -->
        val rp = pages.mapIndexed { index, page ->
            // Don't trust sources and use our own indexing
            ReaderPage(index, page.url, page.imageUrl)
        }
        if (readerPreferences.aggressivePageLoading.get()) {
            rp.forEach {
                if (it.status == Page.State.Queue) {
                    // KMK -->
                    offerPage(it, PriorityPage.ADJACENT)
                    // KMK <--
                }
            }
        }
        return rp
        // SY <--
    }

    /**
     * Loads a page through the queue. Handles re-enqueueing pages if they were evicted from the cache.
     */
    override suspend fun loadPage(page: ReaderPage) = withIOContext {
        val imageUrl = page.imageUrl

        // Check if the image has been deleted
        if (page.status == Page.State.Ready && imageUrl != null && !chapterCache.isImageInCache(imageUrl)) {
            page.status = Page.State.Queue
        }

        // Automatically retry failed pages when subscribed to this page
        if (page.status is Page.State.Error) {
            page.status = Page.State.Queue
        }

        val queuedPages = mutableListOf<PriorityPage>()
        if (page.status == Page.State.Queue) {
            // KMK -->
            queuedPages += offerPage(page, PriorityPage.DEFAULT)
            // KMK <--
        }
        queuedPages += preloadNextPages(page, preloadSize)

        suspendCancellableCoroutine<Nothing> { continuation ->
            continuation.invokeOnCancellation {
                queuedPages.forEach {
                    if (it.page.status == Page.State.Queue) {
                        // KMK -->
                        // The entry may be shared with another subscription (offerPage returns the
                        // queued entry instead of stacking a second one); only the last holder
                        // cancelling removes it from the queue.
                        if (it.holders.decrementAndGet() <= 0) {
                            queuedEntries.remove(it.page.index)?.let { current -> queue.remove(current) }
                            queue.remove(it)
                        }
                        // KMK <--
                    }
                }
            }
        }
    }

    /**
     * Retries a page. This method is only called from user interaction on the viewer.
     */
    override fun retryPage(page: ReaderPage) {
        // KMK -->
        markRetrying(page)
        // KMK <--
        if (page.status is Page.State.Error) {
            page.status = Page.State.Queue
        }
        // EXH -->
        // Grab a new image URL on EXH sources
        if (source.isEhBasedSource()) {
            page.imageUrl = null
        }

        if (readerPreferences.readerInstantRetry.get()) {
            // KMK -->
            // Load it in the next free slot, ahead of the queue, and skip the cached image
            scope.launchIO { loadPageExclusively(page, force = true, onlyIfQueued = false) }
            // KMK <--
        } else {
            // EXH <--
            // KMK -->
            offerPage(page, PriorityPage.RETRY)
            // KMK <--
        }
    }

    override fun recycle() {
        super.recycle()
        scope.cancel()
        queue.clear()
        // KMK -->
        queuedEntries.clear()
        // KMK <--

        // Cache current page list progress for online chapters to allow a faster reopen
        chapter.pages?.let { pages ->
            launchIO {
                try {
                    // Convert to pages without reader information
                    val pagesToSave = pages.map { Page(it.index, it.url, it.imageUrl) }
                    chapterCache.putPageListToCache(chapter.chapter.toDomainChapter()!!, pagesToSave)
                } catch (e: Throwable) {
                    if (e is CancellationException) {
                        throw e
                    }
                }
            }
        }
    }

    /**
     * Preloads the given [amount] of pages after the [currentPage] with a lower priority.
     *
     * @return a list of [PriorityPage] that were added to the [queue]
     */
    private fun preloadNextPages(currentPage: ReaderPage, amount: Int): List<PriorityPage> {
        val pageIndex = currentPage.index
        val pages = currentPage.chapter.pages ?: return emptyList()
        if (pageIndex == pages.lastIndex) return emptyList()

        return pages
            .subList(pageIndex + 1, min(pageIndex + 1 + amount, pages.size))
            .mapNotNull {
                if (it.status == Page.State.Queue) {
                    // KMK -->
                    offerPage(it, PriorityPage.ADJACENT)
                    // KMK <--
                } else {
                    null
                }
            }
    }

    // KMK -->
    /**
     * Shows [page] as loading until its retry runs, straight from whatever it was: Ready for an image that failed to
     * decode, Error for a failed download, or Queue for a page still waiting in the queue. The viewer then drops its
     * Retry button instead of offering another download, and the queue skips every other entry left for the page,
     * which would load it without skipping the cached image or download it twice. Never going through Queue leaves no
     * moment for such an entry to slip in. A page already loading keeps its status.
     */
    private fun markRetrying(page: ReaderPage) {
        if (page.status != Page.State.LoadPage && page.status != Page.State.DownloadImage) {
            page.status = Page.State.LoadPage
        }
    }

    /**
     * Loads the page once no other load of it is running and a load slot is free. The page lock is taken first, so
     * a load holding a slot never waits for anything else.
     *
     * @param onlyIfQueued skip the page unless it is still queued once the lock is taken: a queue entry for a page
     * another load has finished since is stale.
     */
    private suspend fun loadPageExclusively(page: ReaderPage, force: Boolean, onlyIfQueued: Boolean) {
        pageLocks.computeIfAbsent(page.index) { Mutex() }.withLock {
            if (!onlyIfQueued || page.status == Page.State.Queue) {
                loadPermits.withPermit { internalLoadPage(page, force) }
            }
        }
    }
    // KMK <--

    /**
     * Loads the page, retrieving the image URL and downloading the image if necessary.
     * Downloaded images are stored in the chapter cache.
     *
     * @param page the page whose source image has to be downloaded.
     */
    private suspend fun internalLoadPage(page: ReaderPage, force: Boolean) {
        try {
            if (page.imageUrl.isNullOrEmpty()) {
                page.status = Page.State.LoadPage
                page.imageUrl = source.getImageUrl(page)
            }
            val imageUrl = page.imageUrl!!

            if (force || !chapterCache.isImageInCache(imageUrl)) {
                page.status = Page.State.DownloadImage
                val imageResponse = source.getImage(page, dataSaver)
                chapterCache.putImageToCache(imageUrl, imageResponse)
            }

            page.stream = { chapterCache.getImageFile(imageUrl).inputStream() }
            page.status = Page.State.Ready
        } catch (e: Throwable) {
            page.status = Page.State.Error(e)
            if (e is CancellationException) {
                throw e
            }
        }
    }

    // EXH -->
    fun boostPage(page: ReaderPage) {
        if (page.status == Page.State.Queue) {
            scope.launchIO {
                loadPage(page)
            }
        }
    }
    // EXH <--

    /**
     * Enqueues a window of upcoming pages into the concurrent [readerThreads]-bounded worker pool
     * so chapter turns and background translation operate over already-cached page files.
     */
    fun prefetchChapterPages(startIndex: Int, count: Int = preloadSize) {
        val pages = chapter.pages ?: return
        if (pages.isEmpty() || count <= 0) return
        val from = startIndex.coerceIn(0, pages.lastIndex)
        val toExclusive = min(from + count, pages.size)
        // KMK -->
        // Prefetch plan from the Rust core; only its forward window is
        // enqueued here, exactly the [from, toExclusive) range the Kotlin
        // loop below walks. Null (plan mismatch, or a window starting at
        // page 0 where there is no current page) keeps the loop.
        val order = if (from > 0) {
            // prefetch_plans_batch crossing; Kotlin window fallback in bridge.
            RustCoreBridge.prefetchPlansBatch(
                listOf(
                    RustPrefetchRequest(
                        current_index = from - 1,
                        page_count = pages.size,
                        forward = toExclusive - from,
                        backward = 0,
                    ),
                ),
            ).firstOrNull()?.indices?.takeIf { it == (from until toExclusive).toList() }
        } else {
            null
        }
        for (idx in order ?: (from until toExclusive).toList()) {
            // KMK <--
            val target = pages[idx]
            if (target.status == Page.State.Queue) {
                // KMK -->
                offerPage(target, PriorityPage.ADJACENT)
                // KMK <--
            }
        }
    }
}

/**
 * Data class used to keep ordering of pages in order to maintain priority.
 */
private class PriorityPage(
    val page: ReaderPage,
    val priority: Int,
    // KMK -->
    /** Subscriptions waiting on this entry; the queue entry survives until the last one cancels. */
    val holders: AtomicInteger = AtomicInteger(1),
    // KMK <--
) : Comparable<PriorityPage> {
    companion object {
        const val RETRY = 2
        const val DEFAULT = 1
        const val ADJACENT = 0
    }

    // KMK -->
    // Tie-break by page index: same-priority pages load in reading order, and unrelated
    // loaders no longer contend on one process-wide atomic counter just to break ties.
    override fun compareTo(other: PriorityPage): Int {
        val p = other.priority.compareTo(priority)
        return if (p != 0) p else page.index.compareTo(other.page.index)
    }
    // KMK <--
}
