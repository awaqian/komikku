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
import eu.kanade.tachiyomi.core.rust.RustDetectRequest
import eu.kanade.tachiyomi.core.rust.RustImageDecodeRequest
import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/**
 * On-device comic OCR pipeline:
 * 1. Rust core detects candidate speech-bubble regions quickly.
 * 2. ML Kit Text Recognition runs locally (Japanese / Korean / Chinese / Latin fallback)
 *    to extract text lines and cluster them inside detected bubbles (or form standalone boxes).
 */
class PageOcrEngine {

    /**
     * Engine order for the sweep. `mlkit-ja` first because Japanese is the dominant comic script.
     *
     * Clients are created lazily and individually: the bundled CJK recognizers each initialise a
     * native model on first use, and a single-script chapter only ever needs one of them.
     */
    private val engineNames = listOf("mlkit-ja", "mlkit-ko", "mlkit-zh", "mlkit-latin")

    private val recognizers: Map<String, Lazy<TextRecognizer>> = engineNames.associateWith { name ->
        lazy { createRecognizer(name) }
    }

    private fun createRecognizer(name: String): TextRecognizer = when (name) {
        "mlkit-ja" -> TextRecognition.getClient(JapaneseTextRecognizerOptions.Builder().build())
        "mlkit-ko" -> TextRecognition.getClient(KoreanTextRecognizerOptions.Builder().build())
        "mlkit-zh" -> TextRecognition.getClient(ChineseTextRecognizerOptions.Builder().build())
        else -> TextRecognition.getClient(TextRecognizerOptions.Builder().build())
    }

    suspend fun extractRegionsOnDevice(
        imageBytes: ByteArray,
        rtlReadingOrder: Boolean,
        // KMK -->
        pageIndex: Int = 0,
        // KMK <--
    ): Pair<String, List<OcrRegion>> {
        if (imageBytes.isEmpty()) return "empty" to emptyList()

        // KMK -->
        // detect_bubbles_batch crossing; bridge falls back to the legacy
        // per-page detector (then pure Kotlin) when native is absent.
        val bubbleCandidates = RustCoreBridge.detectBubblesBatch(
            listOf(
                RustDetectRequest(
                    page_index = pageIndex,
                    bytes = imageBytes,
                    max_regions = 28,
                    rtl_reading_order = rtlReadingOrder,
                ),
            ),
        )[pageIndex].orEmpty()
        // KMK <--

        val opts = BitmapFactory.Options().apply {
            val probe = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(imageBytes, 0, imageBytes.size, probe)
            // KMK -->
            // Decode plan from the Rust core; bridge fallback mirrors the
            // legacy sample loop (1600x2400 targets) exactly.
            inSampleSize = RustCoreBridge.imageDecodePlansBatch(
                listOf(RustImageDecodeRequest(probe.outWidth, probe.outHeight)),
            ).firstOrNull()?.sampleSize?.coerceAtLeast(1) ?: 1
            // KMK <--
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

            for (engineName in engineNames) {
                val recognizer = runCatching { recognizers.getValue(engineName).value }.getOrNull() ?: continue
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

            val merged = OcrRegionMerger.merge(bubbleCandidates, ocrBlocks, rtlReadingOrder)
            bestEngine to merged
        } finally {
            if (!bitmap.isRecycled) bitmap.recycle()
        }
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
