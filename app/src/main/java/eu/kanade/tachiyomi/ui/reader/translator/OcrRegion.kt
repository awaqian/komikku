package eu.kanade.tachiyomi.ui.reader.translator

import eu.kanade.tachiyomi.core.rust.RustNormalizedRect

/**
 * One translatable region on a page: a detected speech bubble, or a standalone text block that no
 * bubble claimed. [id] is stable for a given page and layout so overlays and cache entries can be
 * matched across recompositions.
 */
data class OcrRegion(
    val id: String,
    val rect: RustNormalizedRect,
    val text: String,
)
