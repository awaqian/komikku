package tachiyomi.domain.library.model

import tachiyomi.domain.manga.model.Manga

data class LibraryManga(
    val manga: Manga,
    val categories: List<Long>,
    val totalChapters: Long,
    val readCount: Long,
    val bookmarkCount: Long,
    // KMK -->
    val bookmarkReadCount: Long,
    val chapterFlags: Long,
    // KMK <--
    val latestUpload: Long,
    val chapterFetchedAt: Long,
    val lastRead: Long,
) {
    val id: Long = manga.id

    // KMK -->
    val unreadCount
        get() = computeUnreadCount(
            totalChapters = totalChapters,
            readCount = readCount,
            bookmarkCount = bookmarkCount,
            bookmarkReadCount = bookmarkReadCount,
            showNotBookmarked = chapterFlags and Manga.CHAPTER_SHOW_NOT_BOOKMARKED != 0L,
            showBookmarked = chapterFlags and Manga.CHAPTER_SHOW_BOOKMARKED != 0L,
        )
    // KMK <--

    val hasBookmarks
        get() = bookmarkCount > 0

    val hasStarted = readCount > 0
}
