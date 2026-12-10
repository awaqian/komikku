package eu.kanade.tachiyomi.ui.reader.translator

import androidx.compose.runtime.Immutable
import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import kotlinx.serialization.Serializable

@Serializable
enum class TranslationTargetLanguage(
    val code: String,
    val displayName: String,
    val shortBadge: String,
) {
    INDONESIAN("id", "Bahasa Indonesia", "ID"),
    ENGLISH("en", "English", "EN"),
}

@Serializable
enum class OcrMode(val label: String, val description: String) {
    ON_DEVICE_MLKIT(
        label = "On-Device (Rust + ML Kit)",
        description = "Deteksi bubble & OCR berjalan lokal di perangkat; hanya teks OCR yang dikirim ke API terjemahan.",
    ),
    CLOUD_VISION(
        label = "Cloud Vision OCR (Opt-in)",
        description = "Mengirim halaman yang diperkecil ke model Vision OpenAI-compatible jika diizinkan secara eksplisit.",
    ),
}

@Immutable
@Serializable
data class TranslatedBubble(
    val id: String,
    val rect: RustNormalizedRect,
    val sourceText: String,
    val translatedText: String,
    val confidence: Float = 1.0f,
)

@Immutable
@Serializable
data class PageTranslationResult(
    val chapterId: Long,
    val pageIndex: Int,
    val pageHash: String,
    val cacheKey: String,
    val targetLang: String,
    val modelId: String,
    val bubbles: List<TranslatedBubble>,
    val ocrEngine: String,
    val createdAtEpochMs: Long,
)

@Immutable
data class ChapterTranslationStatus(
    val chapterId: Long = -1L,
    val enabled: Boolean = false,
    val overlaysVisible: Boolean = true,
    val targetLanguage: TranslationTargetLanguage = TranslationTargetLanguage.INDONESIAN,
    val totalPages: Int = 0,
    val completedPages: Int = 0,
    val failedPages: Int = 0,
    val pendingPages: Int = 0,
    val isProcessing: Boolean = false,
    val lastError: String? = null,
)
