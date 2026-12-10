package eu.kanade.tachiyomi.ui.reader.translator

import android.graphics.BitmapFactory
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.Text
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.TextRecognizer
import com.google.mlkit.vision.text.chinese.ChineseTextRecognizerOptions
import com.google.mlkit.vision.text.japanese.JapaneseTextRecognizerOptions
import com.google.mlkit.vision.text.korean.KoreanTextRecognizerOptions
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume
import kotlin.math.max
import kotlin.math.min

data class OcrRegion(
    val id: String,
    val rect: RustNormalizedRect,
    val text: String,
)

/**
 * On-device comic OCR pipeline:
 * 1. Rust core detects candidate speech-bubble regions quickly.
 * 2. ML Kit Text Recognition runs locally (Japanese / Korean / Chinese / Latin fallback)
 *    to extract text lines and cluster them inside detected bubbles (or form standalone boxes).
 */
class PageOcrEngine {

    private val recognizers: List<Pair<String, TextRecognizer>> by lazy {
        buildList {
            runCatching {
                add("mlkit-ja" to TextRecognition.getClient(JapaneseTextRecognizerOptions.Builder().build()))
            }
            runCatching {
                add("mlkit-ko" to TextRecognition.getClient(KoreanTextRecognizerOptions.Builder().build()))
            }
            runCatching {
                add("mlkit-zh" to TextRecognition.getClient(ChineseTextRecognizerOptions.Builder().build()))
            }
            runCatching {
                add("mlkit-latin" to TextRecognition.getClient(TextRecognizerOptions.Builder().build()))
            }
        }
    }

    suspend fun extractRegionsOnDevice(
        imageBytes: ByteArray,
        rtlReadingOrder: Boolean,
    ): Pair<String, List<OcrRegion>> {
        if (imageBytes.isEmpty()) return "empty" to emptyList()

        val bubbleCandidates = RustCoreBridge.detectBubbleCandidates(
            bytes = imageBytes,
            maxRegions = 28,
            rtlReadingOrder = rtlReadingOrder,
        )

        val opts = BitmapFactory.Options().apply {
            val probe = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(imageBytes, 0, imageBytes.size, probe)
            var sample = 1
            while (probe.outWidth / (sample * 2) >= 1600 || probe.outHeight / (sample * 2) >= 2400) {
                sample *= 2
            }
            inSampleSize = sample
        }
        val bitmap = BitmapFactory.decodeByteArray(imageBytes, 0, imageBytes.size, opts)
            ?: return "decode-failed" to emptyList()

        return try {
            val width = bitmap.width.toFloat().coerceAtLeast(1f)
            val height = bitmap.height.toFloat().coerceAtLeast(1f)
            val inputImage = InputImage.fromBitmap(bitmap, 0)

            var bestEngine = "mlkit-unavailable"
            var bestText: Text? = null
            var bestScore = -1

            for ((engineName, recognizer) in recognizers) {
                val recognized = runCatching { recognizeAsync(recognizer, inputImage) }.getOrNull() ?: continue
                val charCount = recognized.textBlocks.sumOf { it.text.trim().length }
                val cjkBonus = recognized.textBlocks.sumOf { block ->
                    block.text.count { ch -> ch.code in 0x3040..0x30FF || ch.code in 0x4E00..0x9FFF || ch.code in 0xAC00..0xD7AF }
                } * 2
                val score = charCount + cjkBonus
                if (score > bestScore) {
                    bestScore = score
                    bestText = recognized
                    bestEngine = engineName
                }
                if (cjkBonus >= 12) break
            }

            val ocrBlocks = bestText?.textBlocks.orEmpty().mapNotNull { block ->
                val box = block.boundingBox ?: return@mapNotNull null
                val clean = block.text.replace('\n', ' ').trim()
                if (clean.isBlank()) return@mapNotNull null
                val rect = RustNormalizedRect(
                    left = box.left / width,
                    top = box.top / height,
                    right = box.right / width,
                    bottom = box.bottom / height,
                ).clamped()
                rect to clean
            }

            if (ocrBlocks.isEmpty()) {
                return bestEngine to emptyList()
            }

            val merged = mergeOcrWithBubbles(bubbleCandidates, ocrBlocks, rtlReadingOrder)
            bestEngine to merged
        } finally {
            if (!bitmap.isRecycled) bitmap.recycle()
        }
    }

    private fun mergeOcrWithBubbles(
        bubbles: List<RustNormalizedRect>,
        ocrBlocks: List<Pair<RustNormalizedRect, String>>,
        rtlReadingOrder: Boolean,
    ): List<OcrRegion> {
        if (bubbles.isEmpty()) {
            return sortRegions(
                ocrBlocks.mapIndexed { idx, (rect, text) ->
                    OcrRegion(id = "ocr-$idx", rect = rect, text = text)
                },
                rtlReadingOrder,
            )
        }

        val assigned = BooleanArray(ocrBlocks.size)
        val regions = ArrayList<OcrRegion>()

        bubbles.forEachIndexed { bIdx, bubble ->
            val matchedTexts = ArrayList<String>()
            ocrBlocks.forEachIndexed { oIdx, (oRect, text) ->
                if (!assigned[oIdx]) {
                    val cx = (oRect.left + oRect.right) * 0.5f
                    val cy = (oRect.top + oRect.bottom) * 0.5f
                    val padX = 0.015f
                    val padY = 0.015f
                    val centerInside = cx in (bubble.left - padX)..(bubble.right + padX) &&
                        cy in (bubble.top - padY)..(bubble.bottom + padY)
                    if (centerInside || iou(bubble, oRect) > 0.2f) {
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

        // Keep unclustered OCR blocks (narration boxes / SFX outside detected bright bubbles)
        ocrBlocks.forEachIndexed { oIdx, (oRect, text) ->
            if (!assigned[oIdx] && text.length >= 2) {
                regions.add(
                    OcrRegion(
                        id = "span-$oIdx",
                        rect = oRect,
                        text = text,
                    ),
                )
            }
        }

        return sortRegions(regions, rtlReadingOrder)
    }

    private fun sortRegions(regions: List<OcrRegion>, rtlReadingOrder: Boolean): List<OcrRegion> {
        return regions.sortedWith { a, b ->
            val ra = (a.rect.top * 6f).toInt()
            val rb = (b.rect.top * 6f).toInt()
            if (ra != rb) ra.compareTo(rb)
            else if (rtlReadingOrder) b.rect.right.compareTo(a.rect.right)
            else a.rect.left.compareTo(b.rect.left)
        }
    }

    private fun iou(a: RustNormalizedRect, b: RustNormalizedRect): Float {
        val ix0 = max(a.left, b.left)
        val iy0 = max(a.top, b.top)
        val ix1 = min(a.right, b.right)
        val iy1 = min(a.bottom, b.bottom)
        val inter = max(0f, ix1 - ix0) * max(0f, iy1 - iy0)
        if (inter <= 0f) return 0f
        val union = (a.width * a.height) + (b.width * b.height) - inter
        return if (union > 0f) inter / union else 0f
    }

    private suspend fun recognizeAsync(recognizer: TextRecognizer, image: InputImage): Text? =
        suspendCancellableCoroutine { cont ->
            recognizer.process(image)
                .addOnSuccessListener { result ->
                    if (cont.isActive) cont.resume(result)
                }
                .addOnFailureListener {
                    if (cont.isActive) cont.resume(null)
                }
        }
}
