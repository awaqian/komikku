package tachiyomi.domain.library.model

// KMK-only helper. Extracted from LibraryManga.unreadCount so the arithmetic can be property-tested
// without constructing a Manga (which would drag in source-api, kotlinx-datetime and Injekt).
//
// The four counts are aggregates over the same chapter row set, produced by a single GROUP BY in
// `libraryView`. That shared origin is what makes the result non-negative; see
// LibraryUnreadCountInvariantsTest for the exact precondition.

/**
 * Number of chapters still shown as unread for one library entry, given the chapter filter that is
 * active for that entry.
 *
 * @param totalChapters every chapter of the manga (after scanlator exclusion)
 * @param readCount chapters with `read = 1`
 * @param bookmarkCount chapters with `bookmark = 1`
 * @param bookmarkReadCount chapters with `bookmark = 1 AND read = 1`
 * @param showNotBookmarked the entry is filtered to "not bookmarked" chapters
 * @param showBookmarked the entry is filtered to "bookmarked" chapters
 */
internal fun computeUnreadCount(
    totalChapters: Long,
    readCount: Long,
    bookmarkCount: Long,
    bookmarkReadCount: Long,
    showNotBookmarked: Boolean,
    showBookmarked: Boolean,
): Long = when {
    showNotBookmarked -> totalChapters - bookmarkCount - (readCount - bookmarkReadCount)
    showBookmarked -> bookmarkCount - bookmarkReadCount
    else -> totalChapters - readCount
}
