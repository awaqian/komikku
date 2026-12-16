// KMK -->
package eu.kanade.tachiyomi.ui.reader.translator

import android.content.Context
import java.io.File

/**
 * Bundled ONNX OCR models (PP-OCRv4 mobile det + japan rec, Apache-2.0
 * PaddleOCR weights via RapidOCR ModelScope) shipped in
 * `assets/onnx-ocr/` and copied once into `filesDir/onnx-ocr/`, where the
 * Rust core loads them by path. Copy is size-checked so a truncated or
 * stale file from an older app version is replaced; any failure leaves the
 * directory incomplete and [PageOcrEngine] falls back to ML Kit.
 */
object OnnxOcrModels {

    private val FILES = listOf(
        "det.onnx" to 4_745_517L,
        "rec.onnx" to 9_753_335L,
        "dict.txt" to 17_332L,
    )

    /** Returns the model directory, installing bundled models if needed. */
    fun ensureInstalled(context: Context): File {
        val dir = File(context.filesDir, "onnx-ocr")
        runCatching {
            dir.mkdirs()
            for ((name, size) in FILES) {
                val target = File(dir, name)
                if (target.length() == size) continue
                val tmp = File(dir, "$name.tmp")
                context.assets.open("onnx-ocr/$name").use { input ->
                    tmp.outputStream().use { input.copyTo(it) }
                }
                check(tmp.length() == size) { "bundled OCR model $name truncated" }
                tmp.renameTo(target)
            }
        }
        return dir
    }
}
// KMK <--
