package eu.kanade.tachiyomi.ui.reader.viewer.pager

/**
 * The split/double-page exclusivity rule, kept free of [PagerConfig] and preference state so it can
 * be property-tested on the JVM.
 *
 * Why this exists: before 624b2894, toggling `dualPageSplitPaged` while `pageLayout` was
 * `DOUBLE_PAGES` recomputed `doublePages` only in some paths, so the adapter kept chunking pages in
 * pairs while the page holder rendered just `item.first` - every second page silently vanished.
 * Routing every assignment through one rule makes "split pages ⇒ no double pages" hold for every
 * toggle order instead of only the orders someone remembered to handle.
 *
 * Callers pass plain booleans (`pageLayout == PagerConfig.PageLayout.DOUBLE_PAGES`) so this file
 * never has to touch the Android-coupled preference plumbing.
 */
internal object DoublePageRules {
    /** Whether the pager should show two pages side by side. Split pages always win. */
    fun doublePages(isDoublePageLayout: Boolean, dualPageSplit: Boolean): Boolean =
        isDoublePageLayout && !dualPageSplit

    /** Whether to invert the right-to-left pairing order. Meaningless once pages are split. */
    fun invertDoublePages(requested: Boolean, dualPageSplit: Boolean): Boolean =
        requested && !dualPageSplit

    /**
     * `shiftDoublePage` only makes sense while double pages are on, so turning double pages off
     * clears it. Expressed as a function so the "never shifts without double pages" invariant is
     * testable rather than implied by a setter side effect.
     */
    fun shiftDoublePage(requested: Boolean, doublePages: Boolean): Boolean = requested && doublePages
}
