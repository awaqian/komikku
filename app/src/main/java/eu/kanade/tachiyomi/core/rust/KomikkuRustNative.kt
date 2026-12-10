package eu.kanade.tachiyomi.core.rust

/**
 * Raw JNI declarations backed by `libkomikku_rust_core.so`.
 *
 * Callers should use [RustCoreBridge] instead of calling this object directly so
 * devices or builds without the native `.so` transparently use the Kotlin fallback.
 */
internal object KomikkuRustNative {

    val isLoaded: Boolean = runCatching {
        System.loadLibrary("komikku_rust_core")
        true
    }.getOrDefault(false)

    external fun nativeVersion(): String

    external fun nativeHashBytes(bytes: ByteArray): String

    external fun nativeTranslationCacheKey(
        pageHash: String,
        targetLang: String,
        modelId: String,
        promptVersion: Int,
    ): String

    external fun nativeDecodeResize(
        bytes: ByteArray,
        maxWidth: Int,
        maxHeight: Int,
        jpegQuality: Int,
    ): ByteArray

    external fun nativeDetectBubbleCandidates(
        bytes: ByteArray,
        maxRegions: Int,
        rtlReadingOrder: Boolean,
    ): String

    external fun nativeComputeBubbleLayouts(
        inputJson: String,
        viewportWidthDp: Int,
        viewportHeightDp: Int,
    ): String

    external fun nativeQueueEnqueueChapter(chapterId: Long, jobsJson: String): Int

    external fun nativeQueueReprioritize(chapterId: Long, currentPage: Int)

    external fun nativeQueueNextJob(): String

    external fun nativeQueueMarkDone(chapterId: Long, jobId: String, success: Boolean)

    external fun nativeQueueCancelChapter(chapterId: Long)

    external fun nativeQueueProgress(chapterId: Long): String
}
