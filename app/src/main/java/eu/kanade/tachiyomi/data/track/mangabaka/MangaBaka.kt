package eu.kanade.tachiyomi.data.track.mangabaka

import dev.icerock.moko.resources.StringResource
import eu.kanade.tachiyomi.R
import eu.kanade.tachiyomi.data.database.models.Track
import eu.kanade.tachiyomi.data.track.BaseTracker
import eu.kanade.tachiyomi.data.track.DeletableTracker
import eu.kanade.tachiyomi.data.track.model.TrackMangaMetadata
import eu.kanade.tachiyomi.data.track.model.TrackSearch
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import tachiyomi.core.common.util.lang.withIOContext
import tachiyomi.i18n.MR
import tachiyomi.domain.track.model.Track as DomainTrack

/**
 * MangaBaka Tracker (2026 release parity with Aidoku / Mihon ecosystem).
 * Supports Personal Access Token (PAT) or OAuth bearer token against https://api.mangabaka.dev/v1.
 */
class MangaBaka(id: Long) : BaseTracker(id, "MangaBaka"), DeletableTracker {

    companion object {
        const val READING = 1L
        const val COMPLETED = 2L
        const val PAUSED = 3L
        const val DROPPED = 4L
        const val PLAN_TO_READ = 5L
        const val REREADING = 6L

        private const val API_BASE = "https://api.mangabaka.dev/v1"
        private val JSON_MEDIA = "application/json; charset=utf-8".toMediaType()
        private val json = Json { ignoreUnknownKeys = true }
        private val SCORE_LIST = (0..100).map { if (it == 0) "-" else it.toString() }.toImmutableList()
    }

    override fun hasNotStartedReading(status: Long): Boolean = status == PLAN_TO_READ

    override fun getLogo(): Int = R.drawable.brand_mangaupdates

    override fun getStatusList(): List<Long> =
        listOf(READING, COMPLETED, PAUSED, DROPPED, PLAN_TO_READ, REREADING)

    override fun getStatus(status: Long): StringResource? = when (status) {
        READING -> MR.strings.reading
        COMPLETED -> MR.strings.completed
        PAUSED -> MR.strings.on_hold
        DROPPED -> MR.strings.dropped
        PLAN_TO_READ -> MR.strings.plan_to_read
        REREADING -> MR.strings.repeating
        else -> null
    }

    override fun getReadingStatus(): Long = READING

    override fun getRereadingStatus(): Long = REREADING

    override fun getCompletionStatus(): Long = COMPLETED

    override fun getScoreList(): ImmutableList<String> = SCORE_LIST

    override fun indexToScore(index: Int): Double = index.toDouble()

    override fun displayScore(track: DomainTrack): String =
        if (track.score <= 0.0) "-" else track.score.toInt().toString()

    private fun statusToRemote(status: Long): String = when (status) {
        READING -> "reading"
        COMPLETED -> "completed"
        PAUSED -> "paused"
        DROPPED -> "dropped"
        PLAN_TO_READ -> "plan_to_read"
        REREADING -> "rereading"
        else -> "reading"
    }

    private fun remoteToStatus(raw: String?): Long = when (raw?.lowercase()) {
        "reading" -> READING
        "completed" -> COMPLETED
        "paused", "on_hold" -> PAUSED
        "dropped" -> DROPPED
        "plan_to_read", "planned" -> PLAN_TO_READ
        "rereading" -> REREADING
        else -> READING
    }

    private fun authHeaders(builder: Request.Builder): Request.Builder {
        val token = getPassword()
        if (token.isNotBlank()) {
            builder.header("Authorization", "Bearer $token")
        }
        return builder.header("Accept", "application/json")
    }

    override suspend fun update(track: Track, didReadChapter: Boolean): Track = withIOContext {
        if (track.status != COMPLETED && didReadChapter) {
            track.status = READING
        }
        val bodyJson = """{"status":"${statusToRemote(track.status)}","progress":${track.last_chapter_read.toInt()},"score":${track.score.toInt()}}"""
        val req = authHeaders(
            Request.Builder()
                .url("$API_BASE/my/library/${track.remote_id}")
                .patch(bodyJson.toRequestBody(JSON_MEDIA)),
        ).build()
        client.newCall(req).execute().use { /* best-effort sync */ }
        track
    }

    override suspend fun delete(track: DomainTrack) = withIOContext {
        val req = authHeaders(
            Request.Builder()
                .url("$API_BASE/my/library/${track.remoteId}")
                .delete(),
        ).build()
        client.newCall(req).execute().use { }
    }

    override suspend fun bind(track: Track, hasReadChapters: Boolean): Track = withIOContext {
        if (track.status == 0L) {
            track.status = if (hasReadChapters) READING else PLAN_TO_READ
        }
        update(track, hasReadChapters)
    }

    override suspend fun search(query: String): List<TrackSearch> = withIOContext {
        val url = "$API_BASE/series/search".toHttpUrl().newBuilder()
            .addQueryParameter("q", query)
            .build()
        val req = authHeaders(Request.Builder().url(url).get()).build()
        client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) return@withIOContext emptyList()
            val body = resp.body.string()
            val root = runCatching { json.parseToJsonElement(body).jsonObject }.getOrNull()
                ?: return@withIOContext emptyList()
            val data = root["data"]?.jsonArray ?: return@withIOContext emptyList()
            data.mapNotNull { el ->
                val obj = el.jsonObject
                val seriesId = obj["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
                TrackSearch.create(id).apply {
                    remote_id = seriesId
                    title = obj["title"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    summary = obj["description"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    cover_url = obj["cover"]?.jsonObject?.get("raw")?.jsonObject?.get("url")?.jsonPrimitive?.contentOrNull
                        ?: obj["cover_url"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    publishing_status = obj["status"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    publishing_type = obj["type"]?.jsonPrimitive?.contentOrNull ?: "manga"
                    total_chapters = obj["total_chapters"]?.jsonPrimitive?.intOrNull?.toLong() ?: 0L
                    tracking_url = "https://mangabaka.dev/$seriesId"
                }
            }
        }
    }

    override suspend fun refresh(track: Track): Track = withIOContext {
        val req = authHeaders(
            Request.Builder()
                .url("$API_BASE/my/library/${track.remote_id}")
                .get(),
        ).build()
        client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) return@withIOContext track
            val obj = runCatching {
                json.parseToJsonElement(resp.body.string()).jsonObject["data"]?.jsonObject
            }.getOrNull() ?: return@withIOContext track
            applyRemote(track, obj)
        }
        track
    }

    private fun applyRemote(track: Track, obj: JsonObject) {
        track.status = remoteToStatus(obj["status"]?.jsonPrimitive?.contentOrNull)
        obj["progress"]?.jsonPrimitive?.doubleOrNull?.let { track.last_chapter_read = it }
        obj["score"]?.jsonPrimitive?.doubleOrNull?.let { track.score = it }
    }

    override suspend fun login(username: String, password: String) {
        // Accept Personal Access Token as `password` (username can be display label or email)
        saveCredentials(username.ifBlank { "MangaBaka" }, password.trim())
    }

    override suspend fun getMangaMetadata(track: DomainTrack): TrackMangaMetadata =
        TrackMangaMetadata(
            remoteId = track.remoteId,
            title = track.title,
            thumbnailUrl = null,
            description = null,
            authors = null,
            artists = null,
        )
}
