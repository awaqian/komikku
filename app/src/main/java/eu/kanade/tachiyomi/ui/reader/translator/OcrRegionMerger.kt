package eu.kanade.tachiyomi.ui.reader.translator

import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import eu.kanade.tachiyomi.core.rust.RustOcrMergeRequest
import kotlin.math.max
import kotlin.math.min

/**
 * Pure post-processing for the on-device OCR pass: cluster recognised text blocks into the bubble
 * candidates produced by the Rust core, then order the result in reading order.
 *
 * Deliberately free of Android and ML Kit types so the clustering and ordering rules can be
 * exercised by plain JVM property tests instead of only on a device.
 */
internal object OcrRegionMerger {

    private const val CENTER_PAD_X = 0.015f
    private const val CENTER_PAD_Y = 0.015f
    private const val MIN_IOU_FOR_MATCH = 0.2f
    private const val MIN_SPAN_TEXT_LENGTH = 2

    /**
     * Number of vertical buckets used for reading order. Two regions in the same bucket count as one
     * line and are ordered horizontally instead of vertically.
     */
    private const val ROW_BUCKETS_PER_PAGE = 6f

    /**
     * Merge [ocrBlocks] into [bubbles].
     *
     * Every block is consumed by at most one bubble (first bubble in list order wins); blocks left
     * over become standalone regions so narration boxes and SFX outside bright bubbles survive.
     * The returned list is always sorted by [sort].
     */
    fun merge(
        bubbles: List<RustNormalizedRect>,
        ocrBlocks: List<Pair<RustNormalizedRect, String>>,
        rtlReadingOrder: Boolean,
    ): List<OcrRegion> {
        // KMK -->
        // Rust batch merge (a behaviour-preserving port of the Kotlin body
        // below); null on native absence/failure keeps the Kotlin merge.
        RustCoreBridge.mergeRegionsBatch(
            listOf(RustOcrMergeRequest(bubbles, ocrBlocks, rtlReadingOrder)),
        )?.firstOrNull()?.let { regions ->
            return regions.map { OcrRegion(id = it.id, rect = it.rect, text = it.text) }
        }
        // KMK <--
        if (bubbles.isEmpty()) {
            return sort(
                ocrBlocks.mapIndexed { idx, (rect, text) ->
                    OcrRegion(id = "ocr-$idx", rect = rect, text = text)
                },
                rtlReadingOrder,
            )
        }

        val assigned = BooleanArray(ocrBlocks.size)
        val regions = ArrayList<OcrRegion>(bubbles.size + ocrBlocks.size)

        bubbles.forEachIndexed { bIdx, bubble ->
            val matchedTexts = ArrayList<String>(2)
            ocrBlocks.forEachIndexed { oIdx, (oRect, text) ->
                if (!assigned[oIdx]) {
                    val cx = (oRect.left + oRect.right) * 0.5f
                    val cy = (oRect.top + oRect.bottom) * 0.5f
                    val centerInside = cx in (bubble.left - CENTER_PAD_X)..(bubble.right + CENTER_PAD_X) &&
                        cy in (bubble.top - CENTER_PAD_Y)..(bubble.bottom + CENTER_PAD_Y)
                    if (centerInside || iou(bubble, oRect) > MIN_IOU_FOR_MATCH) {
                        assigned[oIdx] = true
                        matchedTexts.add(text)
                    }
                }
            }
            if (matchedTexts.isNotEmpty()) {
                regions.add(
                    OcrRegion(
                        id = "bubble-$bIdx",
                        rect = bubble,
                        text = matchedTexts.joinToString(" "),
                    ),
                )
            }
        }

        // Keep unclustered OCR blocks (narration boxes / SFX outside detected bright bubbles).
        ocrBlocks.forEachIndexed { oIdx, (oRect, text) ->
            if (!assigned[oIdx] && text.length >= MIN_SPAN_TEXT_LENGTH) {
                regions.add(
                    OcrRegion(
                        id = "span-$oIdx",
                        rect = oRect,
                        text = text,
                    ),
                )
            }
        }

        return sort(regions, rtlReadingOrder)
    }

    /**
     * Sort [regions] into reading order: top-to-bottom in coarse rows, then right-to-left for RTL
     * (manga) pages or left-to-right otherwise. Stable, so equal keys keep their input order.
     */
    fun sort(regions: List<OcrRegion>, rtlReadingOrder: Boolean): List<OcrRegion> {
        return regions.sortedWith { a, b ->
            val ra = (a.rect.top * ROW_BUCKETS_PER_PAGE).toInt()
            val rb = (b.rect.top * ROW_BUCKETS_PER_PAGE).toInt()
            when {
                ra != rb -> ra.compareTo(rb)
                rtlReadingOrder -> b.rect.right.compareTo(a.rect.right)
                else -> a.rect.left.compareTo(b.rect.left)
            }
        }
    }

    /** Intersection-over-union of two normalized rects, in `0f..1f`. */
    fun iou(a: RustNormalizedRect, b: RustNormalizedRect): Float {
        val ix0 = max(a.left, b.left)
        val iy0 = max(a.top, b.top)
        val ix1 = min(a.right, b.right)
        val iy1 = min(a.bottom, b.bottom)
        val inter = max(0f, ix1 - ix0) * max(0f, iy1 - iy0)
        if (inter <= 0f) return 0f
        val union = (a.width * a.height) + (b.width * b.height) - inter
        return if (union > 0f) inter / union else 0f
    }
}
