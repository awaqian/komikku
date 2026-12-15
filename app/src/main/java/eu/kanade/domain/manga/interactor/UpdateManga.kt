package eu.kanade.domain.manga.interactor

import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.core.rust.RustScheduleInput
import tachiyomi.domain.manga.interactor.FetchInterval
import tachiyomi.domain.manga.model.Manga
import tachiyomi.domain.manga.model.MangaUpdate
import tachiyomi.domain.manga.repository.MangaRepository
import java.time.Instant
import java.time.ZonedDateTime
import java.time.temporal.ChronoUnit

class UpdateManga(
    private val mangaRepository: MangaRepository,
    private val fetchInterval: FetchInterval,
) {

    suspend fun await(mangaUpdate: MangaUpdate): Boolean {
        return mangaRepository.update(mangaUpdate)
    }

    suspend fun awaitAll(mangaUpdates: List<MangaUpdate>): Boolean {
        return mangaRepository.updateAll(mangaUpdates)
    }

    suspend fun awaitUpdateFetchInterval(
        manga: Manga,
        dateTime: ZonedDateTime = ZonedDateTime.now(),
        window: Pair<Long, Long> = fetchInterval.getWindow(dateTime),
    ): Boolean {
        // KMK -->
        // Manual (negative) fetch intervals need no chapter-derived interval, so
        // the next-update day can come from the Rust domain batch; every other
        // case, and any native failure, keeps the domain FetchInterval path.
        if (manga.fetchInterval < 0) {
            val currentWindow = if (window.first == 0L && window.second == 0L) {
                fetchInterval.getWindow(dateTime)
            } else {
                window
            }
            val latestDate = ZonedDateTime.ofInstant(
                if (manga.lastUpdate > 0) Instant.ofEpochMilli(manga.lastUpdate) else Instant.now(),
                dateTime.zone,
            )
                .toLocalDate()
                .atStartOfDay()
            val timeSinceLatest = ChronoUnit.DAYS.between(latestDate, dateTime).toInt()
            val scheduled = RustCoreBridge.domainSchedule(
                listOf(
                    RustScheduleInput(
                        nextUpdate = manga.nextUpdate,
                        timeSinceLatest = timeSinceLatest,
                        computedInterval = manga.fetchInterval,
                        fetchInterval = manga.fetchInterval,
                    ),
                ),
                currentWindow.first,
                currentWindow.second,
            )?.firstOrNull()
            if (scheduled != null && (scheduled.inWindow || scheduled.day != null)) {
                val nextUpdate = if (scheduled.inWindow) {
                    manga.nextUpdate
                } else {
                    latestDate.plusDays(scheduled.day!!).toEpochSecond(dateTime.offset) * 1000
                }
                return mangaRepository.update(
                    MangaUpdate(id = manga.id, nextUpdate = nextUpdate, fetchInterval = scheduled.interval),
                )
            }
        }
        // KMK <--
        return mangaRepository.update(
            fetchInterval.toMangaUpdate(manga, dateTime, window),
        )
    }

    suspend fun awaitUpdateLastUpdate(mangaId: Long): Boolean {
        return mangaRepository.update(MangaUpdate(id = mangaId, lastUpdate = Instant.now().toEpochMilli()))
    }

    suspend fun awaitUpdateCoverLastModified(mangaId: Long): Boolean {
        return mangaRepository.update(MangaUpdate(id = mangaId, coverLastModified = Instant.now().toEpochMilli()))
    }

    suspend fun awaitUpdateFavorite(mangaId: Long, favorite: Boolean): Boolean {
        val dateAdded = when (favorite) {
            true -> Instant.now().toEpochMilli()
            false -> 0
        }
        return mangaRepository.update(
            MangaUpdate(id = mangaId, favorite = favorite, dateAdded = dateAdded),
        )
    }
}
