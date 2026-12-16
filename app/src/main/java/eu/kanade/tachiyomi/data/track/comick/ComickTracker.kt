package eu.kanade.tachiyomi.data.track.comick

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
 * Comick Tracker (Mihon 2026 parity).
 * Connects to https://api.comick.io for searching and syncing reading list status/scores.
 */
class ComickTracker(id: Long) : BaseTracker(id, "Comick"), DeletableTracker {

    companion object {
        const val READING = 1L
        const val COMPLETED = 2L
        const val ON_HOLD = 3L
        const val DROPPED = 4L
        const val PLAN_TO_READ = 5L

        private const val API_BASE = "https://api.comick.io"
        private val JSON_MEDIA = "application/json; charset=utf-8".toMediaType()
        private val json = Json { ignoreUnknownKeys = true }
        private val SCORE_LIST = (0..10).map { if (it == 0) "-" else it.toString() }.toImmutableList()
    }

    override fun hasNotStartedReading(status: Long): Boolean = status == PLAN_TO_READ

    override fun getLogo(): Int = R.drawable.brand_mangadex

    override fun getStatusList(): List<Long> =
        listOf(READING, COMPLETED, ON_HOLD, DROPPED, PLAN_TO_READ)

    override fun getStatus(status: Long): StringResource? = when (status) {
        READING -> MR.strings.reading
        COMPLETED -> MR.strings.completed
        ON_HOLD -> MR.strings.on_hold
        DROPPED -> MR.strings.dropped
        PLAN_TO_READ -> MR.strings.plan_to_read
        else -> null
    }

    override fun getReadingStatus(): Long = READING

    override fun getRereadingStatus(): Long = -1L

    override fun getCompletionStatus(): Long = COMPLETED

    override fun getScoreList(): ImmutableList<String> = SCORE_LIST

    override fun indexToScore(index: Int): Double = index.toDouble()

    override fun displayScore(track: DomainTrack): String =
        if (track.score <= 0.0) "-" else track.score.toInt().toString()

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
        val payload = """{"id":${track.remote_id},"t":${track.status},"score":${track.score.toInt()},"chap":"${track.last_chapter_read}"}"""
        val req = authHeaders(
            Request.Builder()
                .url("$API_BASE/follow")
                .post(payload.toRequestBody(JSON_MEDIA)),
        ).build()
        client.newCall(req).execute().use { }
        track
    }

    override suspend fun delete(track: DomainTrack) = withIOContext {
        val req = authHeaders(
            Request.Builder()
                .url("$API_BASE/follow/${track.remoteId}")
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
        val url = "$API_BASE/v1.0/search/".toHttpUrl().newBuilder()
            .addQueryParameter("q", query)
            .addQueryParameter("limit", "20")
            .build()
        val req = authHeaders(Request.Builder().url(url).get()).build()
        client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) return@withIOContext emptyList()
            val arr = runCatching { json.parseToJsonElement(resp.body.string()).jsonArray }.getOrNull()
                ?: return@withIOContext emptyList()
            arr.mapNotNull { el ->
                val obj = el.jsonObject
                val cid = obj["id"]?.jsonPrimitive?.longOrNull ?: return@mapNotNull null
                val slug = obj["slug"]?.jsonPrimitive?.contentOrNull.orEmpty()
                val coverKey = obj["md_covers"]?.jsonArray?.firstOrNull()?.jsonObject?.get("b2key")?.jsonPrimitive?.contentOrNull
                TrackSearch.create(id).apply {
                    remote_id = cid
                    title = obj["title"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    summary = obj["desc"]?.jsonPrimitive?.contentOrNull.orEmpty()
                    cover_url = if (!coverKey.isNullOrBlank()) "https://meo.comick.pictures/$coverKey" else ""
                    total_chapters = obj["last_chapter"]?.jsonPrimitive?.doubleOrNull?.toLong() ?: 0L
                    publishing_status = when (obj["status"]?.jsonPrimitive?.intOrNull) {
                        1 -> "Ongoing"
                        2 -> "Completed"
                        3 -> "Cancelled"
                        4 -> "Hiatus"
                        else -> ""
                    }
                    tracking_url = if (slug.isNotBlank()) "https://comick.io/comic/$slug" else "https://comick.io"
                }
            }
        }
    }

    override suspend fun refresh(track: Track): Track = withIOContext {
        val req = authHeaders(
            Request.Builder()
                .url("$API_BASE/follow/${track.remote_id}")
                .get(),
        ).build()
        client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) return@withIOContext track
            val obj = runCatching { json.parseToJsonElement(resp.body.string()).jsonObject }.getOrNull()
                ?: return@withIOContext track
            obj["t"]?.jsonPrimitive?.longOrNull?.let { track.status = it }
            obj["score"]?.jsonPrimitive?.doubleOrNull?.let { track.score = it }
        }
        track
    }

    override suspend fun login(username: String, password: String) {
        saveCredentials(username.ifBlank { "Comick" }, password.trim())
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
