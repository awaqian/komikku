package eu.kanade.tachiyomi.ui.reader.translator

import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

/**
 * Invariants of the OCR post-processing that feeds the translation overlay.
 *
 * The overlay draws exactly one bubble per [OcrRegion], so a duplicated id or an unsorted list shows up
 * on screen as an overlapping or jumping overlay. These properties pin that down without needing a
 * device: [OcrRegionMerger] is pure Kotlin over [RustNormalizedRect].
 */
class OcrRegionMergerPropertyTest {

    private fun randomRect(random: SeededRandom): RustNormalizedRect {
        val left = random.nextFloatIn(0f, 0.85f)
        val top = random.nextFloatIn(0f, 0.85f)
        val width = random.nextFloatIn(0.02f, 0.15f)
        val height = random.nextFloatIn(0.02f, 0.15f)
        return RustNormalizedRect(left, top, left + width, top + height)
    }

    private fun randomText(random: SeededRandom): String {
        val alphabet = "abcXYZ 0123\u3042\u4e2d]"
        val length = 1 + random.nextInt(12)
        return buildString { repeat(length) { append(random.pick(alphabet.toList())) } }
    }

    private fun randomRegions(random: SeededRandom, count: Int): List<OcrRegion> {
        return List(count) { index ->
            OcrRegion(id = "region-$index", rect = randomRect(random), text = randomText(random))
        }
    }

    @Test
    fun `iou is symmetric`() {
        forAll { random ->
            val a = randomRect(random)
            val b = randomRect(random)
            assertEquals(OcrRegionMerger.iou(a, b), OcrRegionMerger.iou(b, a))
        }
    }

    @Test
    fun `iou stays within zero and one`() {
        forAll { random ->
            val iou = OcrRegionMerger.iou(randomRect(random), randomRect(random))
            assertTrue(iou in 0f..1f, "iou out of range: $iou")
        }
    }

    @Test
    fun `iou of a rect with itself is one`() {
        forAll { random ->
            val rect = randomRect(random)
            assertEquals(1f, OcrRegionMerger.iou(rect, rect))
        }
    }

    @Test
    fun `iou of disjoint rects is zero`() {
        val a = RustNormalizedRect(0f, 0f, 0.1f, 0.1f)
        val b = RustNormalizedRect(0.5f, 0.5f, 0.6f, 0.6f)
        assertEquals(0f, OcrRegionMerger.iou(a, b))
        assertEquals(0f, OcrRegionMerger.iou(b, a))
    }

    @Test
    fun `sort keeps every region exactly once`() {
        forAll { random ->
            val regions = randomRegions(random, random.nextInt(30))
            val sorted = OcrRegionMerger.sort(regions, random.nextBoolean())
            assertEquals(regions.size, sorted.size)
            assertEquals(regions.map { it.id }.sorted(), sorted.map { it.id }.sorted())
        }
    }

    @Test
    fun `sort groups regions into non-decreasing rows`() {
        forAll { random ->
            val rtl = random.nextBoolean()
            val sorted = OcrRegionMerger.sort(randomRegions(random, 1 + random.nextInt(30)), rtl)
            sorted.zipWithNext { first, second ->
                val rowFirst = (first.rect.top * 6f).toInt()
                val rowSecond = (second.rect.top * 6f).toInt()
                assertTrue(rowFirst <= rowSecond, "rows out of order: $rowFirst then $rowSecond")
                if (rowFirst == rowSecond) {
                    if (rtl) {
                        assertTrue(first.rect.right >= second.rect.right, "rtl row not right-to-left")
                    } else {
                        assertTrue(first.rect.left <= second.rect.left, "ltr row not left-to-right")
                    }
                }
            }
        }
    }

    @Test
    fun `sort is idempotent`() {
        forAll { random ->
            val rtl = random.nextBoolean()
            val once = OcrRegionMerger.sort(randomRegions(random, random.nextInt(20)), rtl)
            assertEquals(once, OcrRegionMerger.sort(once, rtl))
        }
    }

    @Test
    fun `merge never emits duplicate ids`() {
        forAll { random ->
            val bubbles = List(random.nextInt(12)) { randomRect(random) }
            val blocks = List(random.nextInt(12)) { randomRect(random) to randomText(random) }
            val merged = OcrRegionMerger.merge(bubbles, blocks, random.nextBoolean())
            val ids = merged.map { it.id }
            assertEquals(ids.size, ids.toSet().size, "duplicate overlay ids: $ids")
        }
    }

    @Test
    fun `merge namespaces ids by origin and returns them sorted`() {
        forAll { random ->
            val bubbles = List(1 + random.nextInt(10)) { randomRect(random) }
            val blocks = List(random.nextInt(10)) { randomRect(random) to randomText(random) }
            val rtl = random.nextBoolean()
            val merged = OcrRegionMerger.merge(bubbles, blocks, rtl)
            assertTrue(merged.all { it.id.startsWith("bubble-") || it.id.startsWith("span-") })
            assertEquals(merged, OcrRegionMerger.sort(merged, rtl))
        }
    }

    @Test
    fun `merge keeps standalone blocks when no bubble was detected`() {
        val blocks = listOf(
            RustNormalizedRect(0.1f, 0.1f, 0.2f, 0.2f) to "narration",
            RustNormalizedRect(0.4f, 0.4f, 0.5f, 0.5f) to "sfx",
        )
        val merged = OcrRegionMerger.merge(emptyList(), blocks, rtlReadingOrder = false)
        assertEquals(2, merged.size)
        assertTrue(merged.all { it.id.startsWith("ocr-") })
        assertEquals(setOf("narration", "sfx"), merged.map { it.text }.toSet())
    }

    @Test
    fun `merge never grows past the number of inputs`() {
        forAll { random ->
            val bubbles = List(random.nextInt(15)) { randomRect(random) }
            val blocks = List(random.nextInt(15)) { randomRect(random) to randomText(random) }
            val merged = OcrRegionMerger.merge(bubbles, blocks, random.nextBoolean())
            assertTrue(merged.size <= bubbles.size + blocks.size)
        }
    }

    @Test
    fun `merge puts a block inside a bubble into that bubble`() {
        val bubble = RustNormalizedRect(0.2f, 0.2f, 0.6f, 0.6f)
        val inside = RustNormalizedRect(0.3f, 0.3f, 0.5f, 0.5f)
        val merged = OcrRegionMerger.merge(listOf(bubble), listOf(inside to "hi"), rtlReadingOrder = true)
        assertEquals(1, merged.size)
        assertEquals("bubble-0", merged.single().id)
        assertEquals("hi", merged.single().text)
    }
}
