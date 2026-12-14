package eu.kanade.tachiyomi.ui.reader.viewer.pager

import eu.kanade.tachiyomi.ui.reader.translator.forAll
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Invariant under test (regression guard for 624b2894): "split pages ⇒ no double pages".
 *
 * A paired page holder renders only `item.first` when the pages were split, so any state where
 * `dualPageSplit` and `doublePages` are both on silently drops every second page. Before 624b2894
 * the recomputation only happened on some toggle orders, so the invariant depended on the order in
 * which the user touched the two preferences.
 */
class DoublePageRulesPropertyTest {
    @Test
    fun `double pages require a double page layout and no split`() {
        for (isDoublePageLayout in listOf(false, true)) {
            for (dualPageSplit in listOf(false, true)) {
                val actual = DoublePageRules.doublePages(isDoublePageLayout, dualPageSplit)
                assertEquals(isDoublePageLayout && !dualPageSplit, actual)
                if (dualPageSplit) {
                    assertFalse(actual, "double pages must be off while pages are split")
                }
            }
        }
    }

    @Test
    fun `double pages never turn on without both preconditions`() {
        forAll { random ->
            val isDoublePageLayout = random.nextBoolean()
            val dualPageSplit = random.nextBoolean()
            val actual = DoublePageRules.doublePages(isDoublePageLayout, dualPageSplit)
            if (actual) {
                assertTrue(isDoublePageLayout, "double pages implies a double page layout")
                assertFalse(dualPageSplit, "double pages implies no split")
            }
        }
    }

    @Test
    fun `double pages are monotone in the layout flag`() {
        forAll { random ->
            val dualPageSplit = random.nextBoolean()
            val single = DoublePageRules.doublePages(isDoublePageLayout = false, dualPageSplit = dualPageSplit)
            val double = DoublePageRules.doublePages(isDoublePageLayout = true, dualPageSplit = dualPageSplit)
            assertTrue(single.implies(double), "enabling a double page layout never disables double pages")
        }
    }

    @Test
    fun `inverting is only possible while pages are not split`() {
        forAll { random ->
            val requested = random.nextBoolean()
            val dualPageSplit = random.nextBoolean()
            val actual = DoublePageRules.invertDoublePages(requested, dualPageSplit)
            assertEquals(requested && !dualPageSplit, actual)
            if (dualPageSplit) {
                assertFalse(actual, "inverted pairing is meaningless once pages are split")
            }
        }
    }

    @Test
    fun `shifting is only possible while double pages are on`() {
        forAll { random ->
            val requested = random.nextBoolean()
            val doublePages = random.nextBoolean()
            val actual = DoublePageRules.shiftDoublePage(requested, doublePages)
            assertEquals(requested && doublePages, actual)
            if (!doublePages) {
                assertFalse(actual, "shift offset must be cleared when double pages are off")
            }
        }
    }

    @Test
    fun `every toggle order keeps split pages and double pages exclusive`() {
        val layouts = listOf(PageLayoutModel.SINGLE_PAGE, PageLayoutModel.DOUBLE_PAGES, PageLayoutModel.AUTOMATIC)
        forAll(iterations = 500, seed = 0x5EED_1234_ABCD_624BL) { random ->
            val model = PagerStateModel(random.pick(layouts), dualPageSplit = random.nextBoolean())
            repeat(24) {
                when (random.nextInt(6)) {
                    0 -> model.changePageLayout(random.pick(layouts))
                    1 -> model.changeDualPageSplit(random.nextBoolean())
                    2 -> model.changeInvertDoublePages(random.nextBoolean())
                    3 -> model.toggleShiftDoublePage()
                    4 -> model.setDoublePagesDirectly(random.nextBoolean())
                    5 -> model.reloadAfterSplitToggle()
                }
                assertFalse(
                    model.dualPageSplit && model.doublePages,
                    "split pages and double pages were both on after ${model.trace}",
                )
                if (!model.doublePages) {
                    assertFalse(model.shiftDoublePage, "shift offset survived double pages being off: ${model.trace}")
                }
                if (model.dualPageSplit) {
                    assertFalse(model.invertDoublePages, "inverted pairing survived a split: ${model.trace}")
                }
            }
        }
    }
}

/** Mirrors `PagerConfig.PageLayout`, which is a nested object of `const val` Ints. */
private object PageLayoutModel {
    const val SINGLE_PAGE = 0
    const val DOUBLE_PAGES = 1
    const val AUTOMATIC = 2
}

private fun Boolean.implies(other: Boolean): Boolean = !this || other

/**
 * A faithful, Android-free model of the state machine in `PagerConfig` plus the `ReaderActivity`
 * reload paths that write `config.doublePages` from outside it. Every write goes through
 * [DoublePageRules], exactly like the production code does after this change.
 */
private class PagerStateModel(
    private var pageLayout: Int,
    var dualPageSplit: Boolean,
) {
    var doublePages: Boolean = DoublePageRules.doublePages(
        isDoublePageLayout = pageLayout == PageLayoutModel.DOUBLE_PAGES,
        dualPageSplit = dualPageSplit,
    )
        private set

    var invertDoublePages: Boolean = DoublePageRules.invertDoublePages(
        requested = false,
        dualPageSplit = dualPageSplit,
    )
        private set

    var shiftDoublePage: Boolean = false
        private set

    var autoDoublePages: Boolean = pageLayout == PageLayoutModel.AUTOMATIC
        private set

    private var invertRequested = false
    private var shiftRequested = false

    val trace: String
        get() = "layout=$pageLayout split=$dualPageSplit double=$doublePages shift=$shiftDoublePage " +
            "invert=$invertDoublePages auto=$autoDoublePages"

    /** `readerPreferences.pageLayout.register(...)`, including its `reloadChapterListener` call. */
    fun changePageLayout(layout: Int) {
        pageLayout = layout
        autoDoublePages = layout == PageLayoutModel.AUTOMATIC
        if (!autoDoublePages) {
            doublePages = DoublePageRules.doublePages(
                isDoublePageLayout = layout == PageLayoutModel.DOUBLE_PAGES,
                dualPageSplit = dualPageSplit,
            )
        }
        reloadChapters(doublePages, force = false)
    }

    /** `readerPreferences.dualPageSplitPaged.register(...)` */
    fun changeDualPageSplit(split: Boolean) {
        dualPageSplit = split
        if (!autoDoublePages) {
            doublePages = DoublePageRules.doublePages(
                isDoublePageLayout = pageLayout == PageLayoutModel.DOUBLE_PAGES,
                dualPageSplit = split,
            )
        }
        invertDoublePages = DoublePageRules.invertDoublePages(invertRequested, split)
        reloadChapters(doublePages, force = false)
    }

    /** `readerPreferences.invertDoublePages.register(...)` */
    fun changeInvertDoublePages(requested: Boolean) {
        invertRequested = requested
        invertDoublePages = DoublePageRules.invertDoublePages(requested, dualPageSplit)
    }

    /** The shift toggle in `ReaderActivity.shiftDoublePages()` */
    fun toggleShiftDoublePage() {
        shiftRequested = !shiftRequested
        shiftDoublePage = DoublePageRules.shiftDoublePage(shiftRequested, doublePages)
    }

    /** `PagerConfig.doublePages` setter, including its clamping and "clearing shift" side effect. */
    fun setDoublePagesDirectly(value: Boolean) {
        doublePages = DoublePageRules.doublePages(isDoublePageLayout = value, dualPageSplit = dualPageSplit)
        if (!doublePages) {
            shiftRequested = false
            shiftDoublePage = false
        }
    }

    /**
     * `ReaderActivity`'s `dualPageSplitPaged.changes()` handler, which calls
     * `reloadChapters(!it && <layout allows double pages>, force = true)`.
     */
    fun reloadAfterSplitToggle() {
        val layoutAllows = when (pageLayout) {
            PageLayoutModel.DOUBLE_PAGES -> true
            PageLayoutModel.AUTOMATIC -> true // landscape, the case that enables pairing
            else -> false
        }
        reloadChapters(!dualPageSplit && layoutAllows, force = true)
    }

    /** `ReaderActivity.reloadChapters(doublePages, force)` */
    private fun reloadChapters(doublePages: Boolean, force: Boolean) {
        if (!force && autoDoublePages) {
            // setDoublePageMode(): pairing in landscape only, and never while splitting.
            setDoublePagesDirectly(!dualPageSplit)
        } else {
            setDoublePagesDirectly(doublePages)
        }
    }
}
