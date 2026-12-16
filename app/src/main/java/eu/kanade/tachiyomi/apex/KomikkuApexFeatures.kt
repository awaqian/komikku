package eu.kanade.tachiyomi.apex

import android.app.Notification
import android.content.Context
import android.os.Build
import android.speech.tts.TextToSpeech
import android.view.KeyEvent
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import eu.kanade.tachiyomi.core.rust.uniffi.ApexSearchItem
import eu.kanade.tachiyomi.core.rust.uniffi.CoverCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.GutterCropBounds
import eu.kanade.tachiyomi.core.rust.uniffi.HttpHeaderPair
import eu.kanade.tachiyomi.core.rust.uniffi.LibraryRepairCandidate
import eu.kanade.tachiyomi.core.rust.uniffi.LibraryRepairReport
import eu.kanade.tachiyomi.core.rust.uniffi.MissingChapterSummary
import eu.kanade.tachiyomi.core.rust.uniffi.OpdsEntry
import eu.kanade.tachiyomi.core.rust.uniffi.ReadingEvent
import eu.kanade.tachiyomi.core.rust.uniffi.ReadingWrapReport
import eu.kanade.tachiyomi.core.rust.uniffi.StreamingBackupChunk
import eu.kanade.tachiyomi.core.rust.uniffi.TtsChunk
import eu.kanade.tachiyomi.core.rust.uniffi.YomitanEntry
import eu.kanade.tachiyomi.core.rust.uniffi.apexAnalyzeMissingChapters
import eu.kanade.tachiyomi.core.rust.uniffi.apexBuildFingerprintSpoofJs
import eu.kanade.tachiyomi.core.rust.uniffi.apexChunkNovelForTts
import eu.kanade.tachiyomi.core.rust.uniffi.apexComputeReadingInsights
import eu.kanade.tachiyomi.core.rust.uniffi.apexDetectGutterCrop
import eu.kanade.tachiyomi.core.rust.uniffi.apexFilterLibraryBoolean
import eu.kanade.tachiyomi.core.rust.uniffi.apexLookupYomitan
import eu.kanade.tachiyomi.core.rust.uniffi.apexParseOpdsCatalog
import eu.kanade.tachiyomi.core.rust.uniffi.apexPickSmartCover
import eu.kanade.tachiyomi.core.rust.uniffi.apexPlanLibraryRepair
import eu.kanade.tachiyomi.core.rust.uniffi.apexReassembleBackupStreaming
import eu.kanade.tachiyomi.core.rust.uniffi.apexRedactHttpHeaders
import eu.kanade.tachiyomi.core.rust.uniffi.apexShouldBlockWebviewUrl
import eu.kanade.tachiyomi.core.rust.uniffi.apexSplitBackupStreaming
import java.io.ByteArrayInputStream
import java.util.Locale

/**
 * Content rating preference (Safe / Mixed / 18+ Adult Only).
 */
enum class ContentPreferenceMode(val code: Int) {
    SAFE(0),
    MIXED(1),
    ADULT_ONLY(2),
}

/**
 * Single-crossing Kotlin facade over the Komikku Apex 2026 Rust engine.
 */
object KomikkuApexBridge {

    fun filterLibraryBoolean(
        items: List<ApexSearchItem>,
        query: String,
        contentPreference: ContentPreferenceMode = ContentPreferenceMode.MIXED,
    ): List<Long> = apexFilterLibraryBoolean(items, query, contentPreference.code)

    fun computeReadingInsights(
        events: List<ReadingEvent>,
        nowEpochSec: Long = System.currentTimeMillis() / 1000L,
    ): ReadingWrapReport = apexComputeReadingInsights(events, nowEpochSec)

    fun lookupYomitan(
        query: String,
        dictionary: List<YomitanEntry>,
        maxResults: Int = 10,
    ): List<YomitanEntry> = apexLookupYomitan(query, dictionary, maxResults.coerceIn(1, 50).toUInt())

    fun pickSmartCover(candidates: List<CoverCandidate>): Int = apexPickSmartCover(candidates)

    fun detectGutterCrop(luma: ByteArray, width: Int, height: Int): GutterCropBounds =
        apexDetectGutterCrop(luma, width.toUInt(), height.toUInt())

    fun shouldBlockWebViewUrl(url: String, customBlockedHosts: List<String> = emptyList()): Boolean =
        apexShouldBlockWebviewUrl(url, customBlockedHosts)

    fun redactHttpHeaders(headers: Map<String, String>): Map<String, String> =
        apexRedactHttpHeaders(headers.map { (k, v) -> HttpHeaderPair(k, v) })
            .associate { it.name to it.value }

    fun buildFingerprintSpoofJs(sessionSeed: Long = System.nanoTime()): String =
        apexBuildFingerprintSpoofJs(sessionSeed.toULong())

    fun analyzeMissingChapters(chapterNumbers: List<Float>): MissingChapterSummary =
        apexAnalyzeMissingChapters(chapterNumbers)

    fun planLibraryRepair(entries: List<LibraryRepairCandidate>): LibraryRepairReport =
        apexPlanLibraryRepair(entries)

    fun parseOpdsCatalog(xml: String): List<OpdsEntry> = apexParseOpdsCatalog(xml)

    fun chunkNovelForTts(text: String, maxChars: Int = 260, wpm: Int = 180): List<TtsChunk> =
        apexChunkNovelForTts(text, maxChars.toUInt(), wpm.toUInt())

    fun splitBackupStreaming(payload: ByteArray, chunkSizeBytes: Int = 256 * 1024): List<StreamingBackupChunk> =
        apexSplitBackupStreaming(payload, chunkSizeBytes.toUInt())

    fun reassembleBackupStreaming(chunks: List<StreamingBackupChunk>): ByteArray? =
        apexReassembleBackupStreaming(chunks)
}

/**
 * WebView Ad Blocker & Fingerprint Spoofer helper for Cloudflare/source WebViews.
 */
object WebViewShieldHelper {
    private val EMPTY_RESPONSE = WebResourceResponse(
        "text/plain",
        "utf-8",
        ByteArrayInputStream(ByteArray(0)),
    )

    fun interceptAdRequest(
        request: WebResourceRequest?,
        customBlockedHosts: List<String> = emptyList(),
    ): WebResourceResponse? {
        val url = request?.url?.toString() ?: return null
        return if (KomikkuApexBridge.shouldBlockWebViewUrl(url, customBlockedHosts)) {
            EMPTY_RESPONSE
        } else {
            null
        }
    }

    fun injectFingerprintSpoof(webView: WebView, sessionSeed: Long = System.nanoTime()) {
        val js = KomikkuApexBridge.buildFingerprintSpoofJs(sessionSeed)
        webView.evaluateJavascript(js, null)
    }
}

/**
 * Android 16+ Live Updates status-bar chip helper (graceful no-op on API < 36).
 */
object LiveUpdatesNotifier {
    fun applyPromotedLiveUpdateChip(
        builder: Notification.Builder,
        shortChipText: String,
    ): Notification.Builder {
        if (Build.VERSION.SDK_INT >= 36) {
            runCatching {
                builder.javaClass
                    .getMethod("setRequestPromotedOngoing", Boolean::class.javaPrimitiveType)
                    .invoke(builder, true)
                builder.javaClass
                    .getMethod("setShortCriticalText", String::class.java)
                    .invoke(builder, shortChipText.take(12))
            }
        }
        return builder
    }
}

/**
 * Gamepad navigation mapper for Manga/Novel Reader (TachiyomiJ2K 2026 parity).
 */
enum class GamepadReaderAction {
    NEXT_PAGE,
    PREV_PAGE,
    NEXT_CHAPTER,
    PREV_CHAPTER,
    TOGGLE_AUTOSCROLL,
    TOGGLE_MENU,
    ZOOM_TOGGLE,
}

object GamepadReaderController {
    fun mapKeyEvent(keyCode: Int): GamepadReaderAction? = when (keyCode) {
        KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_BUTTON_R1 -> GamepadReaderAction.NEXT_PAGE
        KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_BUTTON_L1 -> GamepadReaderAction.PREV_PAGE
        KeyEvent.KEYCODE_BUTTON_R2 -> GamepadReaderAction.NEXT_CHAPTER
        KeyEvent.KEYCODE_BUTTON_L2 -> GamepadReaderAction.PREV_CHAPTER
        KeyEvent.KEYCODE_BUTTON_Y -> GamepadReaderAction.TOGGLE_AUTOSCROLL
        KeyEvent.KEYCODE_BUTTON_START, KeyEvent.KEYCODE_BUTTON_X -> GamepadReaderAction.TOGGLE_MENU
        KeyEvent.KEYCODE_BUTTON_A -> GamepadReaderAction.ZOOM_TOGGLE
        else -> null
    }
}

/**
 * Novel / EPUB Text-to-Speech controller backed by Rust sentence chunking.
 */
class NovelTtsController(
    context: Context,
    private val locale: Locale = Locale.getDefault(),
) : TextToSpeech.OnInitListener {
    private var tts: TextToSpeech? = TextToSpeech(context.applicationContext, this)
    private var ready = false

    override fun onInit(status: Int) {
        ready = status == TextToSpeech.SUCCESS
        if (ready) {
            tts?.language = locale
        }
    }

    fun speakChapter(text: String, wordsPerMinute: Int = 180) {
        if (!ready) return
        val chunks = KomikkuApexBridge.chunkNovelForTts(text, 260, wordsPerMinute)
        tts?.stop()
        chunks.forEachIndexed { idx, chunk ->
            val mode = if (idx == 0) TextToSpeech.QUEUE_FLUSH else TextToSpeech.QUEUE_ADD
            tts?.speak(chunk.text, mode, null, "komikku_tts_$idx")
        }
    }

    fun stop() {
        tts?.stop()
    }

    fun shutdown() {
        tts?.stop()
        tts?.shutdown()
        tts = null
        ready = false
    }
}
