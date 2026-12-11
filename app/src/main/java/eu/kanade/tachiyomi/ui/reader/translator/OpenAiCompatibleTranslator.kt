package eu.kanade.tachiyomi.ui.reader.translator

import android.util.Base64
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.IOException
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.random.Random

sealed class TranslationFailure(message: String) : Exception(message) {
    class NotConfigured(reason: String) : TranslationFailure(reason)
    class ApiRejected(statusCode: Int, detail: String) : TranslationFailure("HTTP $statusCode: $detail")
    class ParseError(detail: String) : TranslationFailure(detail)
}

/**
 * OpenAI-compatible & Sub2API-compatible translation client.
 *
 * Credentials (`apiBaseUrl`, `apiModel`, `apiKey`) come strictly from user-entered
 * [TranslationPreferences] (empty by default). API keys are never logged or embedded.
 */
class OpenAiCompatibleTranslator(
    private val httpClient: OkHttpClient,
    private val preferences: TranslationPreferences,
) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    @Serializable
    private data class ChatRequest(
        val model: String,
        val temperature: Float = 0.2f,
        val messages: List<ChatMessage>,
    )

    @Serializable
    private data class ChatMessage(
        val role: String,
        val content: kotlinx.serialization.json.JsonElement,
    )

    @Serializable
    private data class BubbleInputItem(
        val id: String,
        val text: String,
    )

    fun isConfigured(): Boolean {
        return preferences.apiBaseUrl.get().isNotBlank() &&
            preferences.apiModel.get().isNotBlank() &&
            preferences.apiKey.get().isNotBlank()
    }

    suspend fun translateOcrRegions(
        regions: List<OcrRegion>,
        targetLanguage: TranslationTargetLanguage,
    ): List<TranslatedBubble> = withContext(Dispatchers.IO) {
        if (regions.isEmpty()) return@withContext emptyList()

        val endpoint = resolveEndpointOrThrow()
        val model = preferences.apiModel.get().trim()
        val apiKey = preferences.apiKey.get().trim()

        val payload = regions.map { BubbleInputItem(id = it.id, text = it.text) }
        val systemPrompt = buildTextSystemPrompt(targetLanguage)
        val userPrompt = "Translate these manga speech bubbles in reading order and return ONLY JSON array `[{\"id\":...,\"translation\":...}]`:\n" +
            json.encodeToString(payload)

        val requestBody = ChatRequest(
            model = model,
            messages = listOf(
                ChatMessage("system", kotlinx.serialization.json.JsonPrimitive(systemPrompt)),
                ChatMessage("user", kotlinx.serialization.json.JsonPrimitive(userPrompt)),
            ),
        )

        val rawResponse = executeChatCompletion(endpoint, apiKey, json.encodeToString(requestBody))
        val translationMap = parseIdTranslationArray(rawResponse)

        regions.map { region ->
            val translated = translationMap[region.id]?.takeIf { it.isNotBlank() } ?: region.text
            TranslatedBubble(
                id = region.id,
                rect = region.rect,
                sourceText = region.text,
                translatedText = translated,
            )
        }
    }

    /**
     * Cloud Vision OCR + translation path. Must ONLY be invoked when the user has
     * explicitly enabled `allowSendRawImagesToCloud` in Settings.
     */
    suspend fun translatePageViaCloudVision(
        imageBytes: ByteArray,
        targetLanguage: TranslationTargetLanguage,
    ): List<TranslatedBubble> = withContext(Dispatchers.IO) {
        if (!preferences.allowSendRawImagesToCloud.get()) {
            throw TranslationFailure.NotConfigured(
                "Pengiriman gambar mentah ke Cloud Vision dinonaktifkan. Aktifkan izin di Settings -> Auto-Translate atau gunakan mode On-Device.",
            )
        }
        val endpoint = resolveEndpointOrThrow()
        val model = preferences.apiModel.get().trim()
        val apiKey = preferences.apiKey.get().trim()

        val resized = RustCoreBridge.decodeAndResize(
            bytes = imageBytes,
            maxWidth = 1280,
            maxHeight = 1920,
            jpegQuality = 82,
        )
        val b64 = Base64.encodeToString(resized, Base64.NO_WRAP)
        val dataUrl = "data:image/jpeg;base64,$b64"

        val systemPrompt = buildVisionSystemPrompt(targetLanguage)
        val userContent = JsonArray(
            listOf(
                JsonObject(
                    mapOf(
                        "type" to kotlinx.serialization.json.JsonPrimitive("text"),
                        "text" to kotlinx.serialization.json.JsonPrimitive(
                            "Detect all comic speech bubbles and narration boxes. Return ONLY JSON array `[{\"left\":0.0,\"top\":0.0,\"right\":0.5,\"bottom\":0.2,\"source\":\"...\",\"translation\":\"...\"}]` with normalized [0..1] coordinates.",
                        ),
                    ),
                ),
                JsonObject(
                    mapOf(
                        "type" to kotlinx.serialization.json.JsonPrimitive("image_url"),
                        "image_url" to JsonObject(
                            mapOf("url" to kotlinx.serialization.json.JsonPrimitive(dataUrl)),
                        ),
                    ),
                ),
            ),
        )

        val requestBody = ChatRequest(
            model = model,
            messages = listOf(
                ChatMessage("system", kotlinx.serialization.json.JsonPrimitive(systemPrompt)),
                ChatMessage("user", userContent),
            ),
        )

        val rawResponse = executeChatCompletion(endpoint, apiKey, json.encodeToString(requestBody))
        parseVisionBubbleArray(rawResponse)
    }

    internal fun normalizeChatCompletionsUrl(rawBaseUrl: String): String {
        val trimmed = rawBaseUrl.trim().trimEnd('/')
        return when {
            trimmed.endsWith("/chat/completions") -> trimmed
            trimmed.endsWith("/v1") -> "$trimmed/chat/completions"
            else -> "$trimmed/v1/chat/completions"
        }
    }

    private fun resolveEndpointOrThrow(): String {
        val base = preferences.apiBaseUrl.get().trim()
        val model = preferences.apiModel.get().trim()
        val key = preferences.apiKey.get().trim()
        if (base.isEmpty() || model.isEmpty() || key.isEmpty()) {
            throw TranslationFailure.NotConfigured(
                "Konfigurasi API belum lengkap. Isi Base URL, Model, dan API Key di Settings -> Auto-Translate.",
            )
        }
        return normalizeChatCompletionsUrl(base)
    }

    private suspend fun executeChatCompletion(endpoint: String, apiKey: String, bodyJson: String): String {
        val maxAttempts = 3
        var lastError: Throwable? = null

        for (attempt in 0 until maxAttempts) {
            currentCoroutineContext().ensureActive()
            val req = Request.Builder()
                .url(endpoint)
                .header("Authorization", "Bearer $apiKey")
                .header("Content-Type", "application/json")
                .post(bodyJson.toRequestBody("application/json; charset=utf-8".toMediaType()))
                .build()

            try {
                return executeSingleCall(req, apiKey)
            } catch (e: CancellationException) {
                throw e
            } catch (e: RetryableHttpException) {
                lastError = e.failure
                if (attempt == maxAttempts - 1) throw e.failure
                val backoffMs = e.retryAfterMs ?: computeBackoffMs(attempt)
                delay(backoffMs)
            } catch (e: IOException) {
                val safeMsg = (e.message ?: "Koneksi terputus").replace(apiKey, "[REDACTED]")
                val wrapped = IOException(safeMsg, e)
                lastError = wrapped
                if (attempt == maxAttempts - 1) throw wrapped
                delay(computeBackoffMs(attempt))
            }
        }
        throw lastError ?: TranslationFailure.ApiRejected(0, "Gagal menghubungi endpoint terjemahan")
    }

    private suspend fun executeSingleCall(req: Request, apiKey: String): String {
        val call = httpClient.newCall(req)
        return suspendCancellableCoroutine { cont ->
            cont.invokeOnCancellation { call.cancel() }
            call.enqueue(
                object : Callback {
                    override fun onFailure(call: Call, e: IOException) {
                        if (cont.isActive) {
                            cont.resumeWithException(e)
                        }
                    }

                    override fun onResponse(call: Call, response: Response) {
                        response.use { resp ->
                            val raw = runCatching { resp.body.string() }.getOrDefault("")
                            if (!resp.isSuccessful) {
                                val safeDetail = raw.take(240).replace(apiKey, "[REDACTED]")
                                val failure = TranslationFailure.ApiRejected(resp.code, safeDetail)
                                if (resp.code in RETRYABLE_HTTP_CODES) {
                                    val retryAfterMs = resp.header("Retry-After")
                                        ?.trim()
                                        ?.toLongOrNull()
                                        ?.times(1000L)
                                        ?.coerceIn(500L, 10_000L)
                                    cont.resumeWithException(RetryableHttpException(failure, retryAfterMs))
                                } else {
                                    cont.resumeWithException(failure)
                                }
                                return
                            }

                            val result = runCatching {
                                val root = runCatching { json.parseToJsonElement(raw).jsonObject }
                                    .getOrElse { throw TranslationFailure.ParseError("Respons API bukan JSON valid") }
                                val choices = root["choices"]?.jsonArray
                                    ?: throw TranslationFailure.ParseError("Field `choices` tidak ditemukan pada respons")
                                val firstMsg = choices.firstOrNull()?.jsonObject?.get("message")?.jsonObject
                                    ?: throw TranslationFailure.ParseError("Field `message` kosong pada respons")
                                firstMsg["content"]?.jsonPrimitive?.contentOrNull
                                    ?: throw TranslationFailure.ParseError("Konten terjemahan kosong")
                            }
                            result.fold(
                                onSuccess = { content ->
                                    if (cont.isActive) cont.resume(content)
                                },
                                onFailure = { err ->
                                    if (cont.isActive) cont.resumeWithException(err)
                                },
                            )
                        }
                    }
                },
            )
        }
    }

    private fun computeBackoffMs(attempt: Int): Long {
        val base = 600L * (1L shl attempt.coerceAtMost(4))
        val jitter = Random.nextLong(0L, 250L)
        return (base + jitter).coerceAtMost(8_000L)
    }

    private class RetryableHttpException(
        val failure: TranslationFailure.ApiRejected,
        val retryAfterMs: Long?,
    ) : Exception(failure.message, failure)

    companion object {
        private val RETRYABLE_HTTP_CODES = setOf(408, 429, 500, 502, 503, 504)
    }

    private fun parseIdTranslationArray(content: String): Map<String, String> {
        val cleaned = extractJsonArraySlice(content)
        val arr = runCatching { json.parseToJsonElement(cleaned).jsonArray }
            .getOrElse { throw TranslationFailure.ParseError("Gagal mengurai JSON terjemahan") }
        val map = LinkedHashMap<String, String>(arr.size)
        for (el in arr) {
            val obj = el.jsonObject
            val id = obj["id"]?.jsonPrimitive?.contentOrNull ?: continue
            val tr = obj["translation"]?.jsonPrimitive?.contentOrNull
                ?: obj["text"]?.jsonPrimitive?.contentOrNull
                ?: continue
            map[id] = tr.trim()
        }
        return map
    }

    private fun parseVisionBubbleArray(content: String): List<TranslatedBubble> {
        val cleaned = extractJsonArraySlice(content)
        val arr = runCatching { json.parseToJsonElement(cleaned).jsonArray }
            .getOrElse { throw TranslationFailure.ParseError("Gagal mengurai JSON Vision OCR") }
        return arr.mapIndexedNotNull { idx, el ->
            val obj = el.jsonObject
            val left = obj["left"]?.jsonPrimitive?.floatOrNull ?: return@mapIndexedNotNull null
            val top = obj["top"]?.jsonPrimitive?.floatOrNull ?: return@mapIndexedNotNull null
            val right = obj["right"]?.jsonPrimitive?.floatOrNull ?: return@mapIndexedNotNull null
            val bottom = obj["bottom"]?.jsonPrimitive?.floatOrNull ?: return@mapIndexedNotNull null
            val src = obj["source"]?.jsonPrimitive?.contentOrNull.orEmpty()
            val tr = obj["translation"]?.jsonPrimitive?.contentOrNull ?: return@mapIndexedNotNull null
            TranslatedBubble(
                id = "vision-$idx",
                rect = RustNormalizedRect(left, top, right, bottom).clamped(),
                sourceText = src.trim(),
                translatedText = tr.trim(),
            )
        }
    }

    private fun extractJsonArraySlice(raw: String): String {
        val stripped = raw.trim()
            .removePrefix("```json")
            .removePrefix("```")
            .removeSuffix("```")
            .trim()
        val start = stripped.indexOf('[')
        val end = stripped.lastIndexOf(']')
        return if (start >= 0 && end > start) stripped.substring(start, end + 1) else stripped
    }

    private fun buildTextSystemPrompt(lang: TranslationTargetLanguage): String {
        return when (lang) {
            TranslationTargetLanguage.INDONESIAN ->
                "Kamu penerjemah komik profesional ke Bahasa Indonesia natural, ringkas, dan ekspresif agar muat di balon dialog. Pertahankan nama karakter dan istilah penting. Balas HANYA dengan JSON array."
            TranslationTargetLanguage.ENGLISH ->
                "You are a professional manga/comic translator into concise, natural English dialogue that fits speech bubbles. Reply ONLY with a JSON array."
        }
    }

    private fun buildVisionSystemPrompt(lang: TranslationTargetLanguage): String {
        return when (lang) {
            TranslationTargetLanguage.INDONESIAN ->
                "Ekstrak teks balon komik lalu terjemahkan ke Bahasa Indonesia yang ringkas dan natural. Balas HANYA JSON array berisi koordinat ternormalisasi [0..1], source, dan translation."
            TranslationTargetLanguage.ENGLISH ->
                "Extract comic speech bubble text and translate into natural, concise English. Reply ONLY with a JSON array of normalized [0..1] boxes, source, and translation."
        }
    }
}
