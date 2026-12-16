package eu.kanade.tachiyomi.ui.reader.translator

import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustRetryAttempt
// KMK -->
// KMK <--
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
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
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

    // KMK -->
    /**
     * Fetch the model list from the configured OpenAI-compatible endpoint
     * (`GET {baseUrl}/v1/models`) using the stored API key.
     * Throws [TranslationFailure] with a user-readable message on
     * missing configuration, auth rejection, or network failure.
     */
    suspend fun fetchAvailableModels(): List<String> = withContext(Dispatchers.IO) {
        val base = preferences.apiBaseUrl.get().trim()
        val apiKey = preferences.apiKey.get().trim()
        if (base.isEmpty() || apiKey.isEmpty()) {
            throw TranslationFailure.NotConfigured(
                "Isi API Base URL dan API Key terlebih dahulu untuk mengambil daftar model.",
            )
        }
        val endpoint = normalizeModelsUrl(base)
        val req = Request.Builder()
            .url(endpoint)
            .header("Authorization", "Bearer $apiKey")
            .header("Accept", "application/json")
            .get()
            .build()
        val raw = executeModelsCall(req, apiKey)
        parseModelIdArray(raw)
    }

    /**
     * Test the configured endpoint by fetching the model list.
     * Returns a human-readable summary on success; throws on failure.
     */
    suspend fun testConnection(): String {
        val models = fetchAvailableModels()
        val selected = preferences.apiModel.get().trim()
        return when {
            models.isEmpty() -> "Koneksi berhasil, tetapi server tidak mengembalikan model apa pun."
            selected.isNotBlank() && selected in models ->
                "Koneksi berhasil. ${models.size} model tersedia; model terpilih ($selected) ada di daftar."
            selected.isNotBlank() ->
                "Koneksi berhasil. ${models.size} model tersedia, tetapi model terpilih ($selected) tidak ada di daftar server."
            else -> "Koneksi berhasil. ${models.size} model tersedia; pilih salah satu dari daftar model."
        }
    }

    internal fun normalizeModelsUrl(rawBaseUrl: String): String {
        // KMK -->
        rustNormalizedUrls(rawBaseUrl)?.let { return it.first }
        // KMK <--
        val trimmed = rawBaseUrl.trim().trimEnd('/')
        return when {
            trimmed.endsWith("/models") -> trimmed
            trimmed.endsWith("/chat/completions") -> trimmed.removeSuffix("/chat/completions") + "/models"
            trimmed.endsWith("/v1") -> "$trimmed/models"
            else -> "$trimmed/v1/models"
        }
    }

    private fun parseModelIdArray(raw: String): List<String> {
        val root = runCatching { json.parseToJsonElement(raw).jsonObject }
            .getOrElse { throw TranslationFailure.ParseError("Respons daftar model bukan JSON valid") }
        val data = root["data"]?.jsonArray
            ?: throw TranslationFailure.ParseError("Field `data` tidak ditemukan pada respons daftar model")
        return data.mapNotNull { el ->
            runCatching { el.jsonObject["id"]?.jsonPrimitive?.contentOrNull }.getOrNull()
        }.filter { it.isNotBlank() }.distinct().sorted()
    }

    private suspend fun executeModelsCall(req: Request, apiKey: String): String {
        val call = httpClient.newCall(req)
        return suspendCancellableCoroutine { cont ->
            cont.invokeOnCancellation { call.cancel() }
            call.enqueue(
                object : Callback {
                    override fun onFailure(call: Call, e: IOException) {
                        if (cont.isActive) {
                            val safeMsg = (e.message ?: "Koneksi terputus").replace(apiKey, "[REDACTED]")
                            cont.resumeWithException(
                                IOException("Gagal menghubungi server model: $safeMsg", e),
                            )
                        }
                    }

                    override fun onResponse(call: Call, response: Response) {
                        response.use { resp ->
                            val raw = runCatching { resp.body.string() }.getOrDefault("")
                            if (!resp.isSuccessful) {
                                val safeDetail = raw.take(240).replace(apiKey, "[REDACTED]")
                                val hint = if (resp.code == 401 || resp.code == 403) {
                                    "API Key ditolak server (HTTP ${resp.code}). Periksa API Key dan Base URL."
                                } else {
                                    "Server menolak permintaan daftar model (HTTP ${resp.code}): $safeDetail"
                                }
                                if (cont.isActive) {
                                    cont.resumeWithException(TranslationFailure.ApiRejected(resp.code, hint))
                                }
                                return
                            }
                            if (cont.isActive) cont.resume(raw)
                        }
                    }
                },
            )
        }
    }
    // KMK <--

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

    internal fun normalizeChatCompletionsUrl(rawBaseUrl: String): String {
        // KMK -->
        rustNormalizedUrls(rawBaseUrl)?.let { return it.second }
        // KMK <--
        val trimmed = rawBaseUrl.trim().trimEnd('/')
        return when {
            trimmed.endsWith("/chat/completions") -> trimmed
            trimmed.endsWith("/v1") -> "$trimmed/chat/completions"
            else -> "$trimmed/v1/chat/completions"
        }
    }

    // KMK -->
    /** Rust settings batch (kind 5); null on native absence/invalid scheme -> Kotlin rules. */
    private fun rustNormalizedUrls(rawBaseUrl: String): Pair<String, String>? {
        val row = RustCoreBridge.SettingRow(kind = 5, textValue = rawBaseUrl)
        val out = RustCoreBridge.settingsNormalizeBatch(listOf(row))?.singleOrNull() ?: return null
        if (out.error.isNotEmpty()) return null
        return out.textValue to out.secondaryText
    }
    // KMK <--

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
        val maxAttempts = RetryBackoff.MAX_ATTEMPTS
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
                // KMK -->
                val backoffMs = computeBackoffMs(attempt, e.retryAfterMs)
                // KMK <--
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

    // KMK -->
    /**
     * Retry delay through the Rust domain batch (`batch_retry_delays`), which also
     * applies the `Retry-After` selection. Jitter is sampled here so the random
     * stream matches the Kotlin rule; on native failure the Kotlin rule decides.
     */
    private fun computeBackoffMs(attempt: Int, retryAfterMs: Long? = null): Long {
        val jitterMs = Random.Default.nextLong(0L, 250L).toInt()
        val native = RustCoreBridge.domainRetryDelays(
            listOf(RustRetryAttempt(attempt, jitterMs, retryAfterMs)),
        )?.firstOrNull()
        return native ?: retryAfterMs ?: RetryBackoff.delayMs(attempt, Random.Default)
    }
    // KMK <--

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

    /**
     * Slice the reply down to its JSON array. A candidate is only accepted once it parses, so prose
     * around the payload that happens to contain brackets cannot truncate it.
     */
    private fun extractJsonArraySlice(raw: String): String {
        // KMK -->
        // Rust domain batch slices first; the slice is only trusted once it passes
        // the same array-of-objects predicate, otherwise the Kotlin parser decides
        // (including its widest-range parse-error path).
        val nativeSlice = RustCoreBridge.domainResponseSlices(listOf(raw))?.firstOrNull()
        if (nativeSlice != null &&
            runCatching {
                json.parseToJsonElement(nativeSlice).jsonArray.all { it is JsonObject }
            }.getOrDefault(false)
        ) {
            return nativeSlice
        }
        // KMK <--
        return TranslationResponseParser.extractJsonArraySlice(raw) { candidate ->
            // Require an array of objects, so a numeric reference in prose ("see [1]") is not mistaken
            // for the payload.
            runCatching { json.parseToJsonElement(candidate).jsonArray.all { it is JsonObject } }.getOrDefault(false)
        }
    }

    private fun buildTextSystemPrompt(lang: TranslationTargetLanguage): String {
        return when (lang) {
            TranslationTargetLanguage.INDONESIAN ->
                "Kamu penerjemah komik profesional ke Bahasa Indonesia natural, ringkas, dan ekspresif agar muat di balon dialog. Pertahankan nama karakter dan istilah penting. Balas HANYA dengan JSON array."
            TranslationTargetLanguage.ENGLISH ->
                "You are a professional manga/comic translator into concise, natural English dialogue that fits speech bubbles. Reply ONLY with a JSON array."
        }
    }
}
