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
