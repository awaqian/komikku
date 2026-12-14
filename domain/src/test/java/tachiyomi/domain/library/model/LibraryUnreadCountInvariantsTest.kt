package tachiyomi.domain.library.model

import io.kotest.matchers.shouldBe
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.parallel.Execution
import org.junit.jupiter.api.parallel.ExecutionMode

/**
 * Property tests for [computeUnreadCount], the arithmetic behind the library unread badge.
 *
 * The four inputs are aggregates produced by one `GROUP BY` in `libraryView`, so they are always
 * consistent with a concrete set of chapters. These tests generate such a set, derive the four
 * counts from it, and check the formula against a direct count over the same set. That is the
 * invariant the SQL rewrite of `libraryView` has to preserve: if `readCount`, `bookmarkCount` and
 * `bookmarkReadCount` were ever aggregated over different row sets, the badge would go negative.
 */
@Execution(ExecutionMode.CONCURRENT)
class LibraryUnreadCountInvariantsTest {

    /** One chapter, reduced to the two bits the aggregate cares about. */
    private data class Row(val read: Boolean, val bookmarked: Boolean)

    private fun unreadFor(rows: List<Row>, showNotBookmarked: Boolean, showBookmarked: Boolean): Long =
        computeUnreadCount(
            totalChapters = rows.size.toLong(),
            readCount = rows.count { it.read }.toLong(),
            bookmarkCount = rows.count { it.bookmarked }.toLong(),
            bookmarkReadCount = rows.count { it.read && it.bookmarked }.toLong(),
            showNotBookmarked = showNotBookmarked,
            showBookmarked = showBookmarked,
        )

    private fun randomRows(random: java.util.Random): List<Row> =
        List(random.nextInt(60)) {
            Row(read = random.nextInt(4) != 0, bookmarked = random.nextInt(20) == 0)
        }

    @Test
    fun `matches a direct count over the same chapter set`() {
        val random = java.util.Random(0x0B00_C0DE)

        repeat(500) {
            val rows = randomRows(random)
            val expectedAll = rows.count { !it.read }.toLong()
            val expectedBookmarked = rows.count { it.bookmarked && !it.read }.toLong()
            val expectedNotBookmarked = rows.count { !it.bookmarked && !it.read }.toLong()

            // The two filters are mutually exclusive in the UI, so each is checked on its own.
            unreadFor(rows, showNotBookmarked = false, showBookmarked = false) shouldBe expectedAll
            unreadFor(rows, showNotBookmarked = false, showBookmarked = true) shouldBe expectedBookmarked
            unreadFor(rows, showNotBookmarked = true, showBookmarked = false) shouldBe expectedNotBookmarked
        }
    }

    @Test
    fun `never exceeds the chapter count and is never negative`() {
        val random = java.util.Random(0x1_0000)

        repeat(500) {
            val rows = randomRows(random)
            val total = rows.size.toLong()

            for (notBookmarked in listOf(false, true)) {
                for (bookmarked in listOf(false, true)) {
                    val unread = unreadFor(rows, notBookmarked, bookmarked)
                    assertTrue(unread >= 0L, "unread count went negative: $unread for $rows")
                    assertTrue(unread <= total, "unread count $unread exceeds the $total chapters")
                }
            }
        }
    }

    @Test
    fun `unread plus read equals the chapter count for the unfiltered case`() {
        val random = java.util.Random(0x2_0000)

        repeat(500) {
            val rows = randomRows(random)
            val readCount = rows.count { it.read }.toLong()
            val unread = unreadFor(rows, showNotBookmarked = false, showBookmarked = false)

            (unread + readCount) shouldBe rows.size.toLong()
        }
    }

    @Test
    fun `a completely read manga has nothing unread`() {
        val random = java.util.Random(0x3_0000)

        repeat(200) {
            val rows = List(random.nextInt(40)) { Row(read = true, bookmarked = random.nextBoolean()) }
            for (notBookmarked in listOf(false, true)) {
                for (bookmarked in listOf(false, true)) {
                    unreadFor(rows, notBookmarked, bookmarked) shouldBe 0L
                }
            }
        }
    }

    @Test
    fun `a manga without chapters reports nothing unread`() {
        for (notBookmarked in listOf(false, true)) {
            for (bookmarked in listOf(false, true)) {
                computeUnreadCount(
                    totalChapters = 0L,
                    readCount = 0L,
                    bookmarkCount = 0L,
                    bookmarkReadCount = 0L,
                    showNotBookmarked = notBookmarked,
                    showBookmarked = bookmarked,
                ) shouldBe 0L
            }
        }
    }

    @Test
    fun `inconsistent aggregates are what makes the badge negative`() {
        // Pins the precondition the SQL has to keep: bookmarkReadCount is bounded below by the
        // inclusion-exclusion term. Breaking it is exactly how the aggregate rewrite would fail.
        val total = 10L
        val read = 10L
        val bookmark = 10L

        computeUnreadCount(
            total,
            read,
            bookmark,
            bookmarkReadCount = 10L,
            showNotBookmarked = true,
            showBookmarked = false,
        ) shouldBe 0L
        computeUnreadCount(
            total,
            read,
            bookmark,
            bookmarkReadCount = 0L,
            showNotBookmarked = true,
            showBookmarked = false,
        ) shouldBe -10L
    }

    @Test
    fun `the not-bookmarked branch counts unread non-bookmarked chapters`() {
        val random = java.util.Random(0x4_0000)

        repeat(500) {
            val rows = randomRows(random)
            val total = rows.size.toLong()
            val read = rows.count { it.read }.toLong()
            val bookmark = rows.count { it.bookmarked }.toLong()
            val bookmarkRead = rows.count { it.read && it.bookmarked }.toLong()

            // The precondition holds for any real chapter set.
            assertTrue(
                bookmarkRead >= maxOf(0L, read + bookmark - total),
                "aggregates are inconsistent: read=$read bookmark=$bookmark bookmarkRead=$bookmarkRead total=$total",
            )

            val unread = computeUnreadCount(
                total,
                read,
                bookmark,
                bookmarkRead,
                showNotBookmarked = true,
                showBookmarked = false,
            )
            unread shouldBe rows.count { !it.bookmarked && !it.read }.toLong()
        }
    }
}
