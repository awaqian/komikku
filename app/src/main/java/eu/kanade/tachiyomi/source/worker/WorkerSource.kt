package eu.kanade.tachiyomi.source.worker

import android.content.Context
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SChapterImpl
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaImpl
import eu.kanade.tachiyomi.source.online.HttpSource
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.URLEncoder
import java.util.concurrent.TimeUnit

/**
 * Mode Worker: kasih link Worker (mis. https://komikku-sources.nama.workers.dev)
 * langsung jadi katalog source, tanpa ekstensi APK dan tanpa modul WASM lokal.
 *
 * Protokol `komikku-worker/1` (template: worker-template/ di repo):
 *   GET {link}/catalog.json
 *     -> {"format":"komikku-worker/1","sources":[
 *          {"id":"mangadex","name":"MangaDex","lang":"en",
 *           "baseUrl":"https://mangadex.org","versionId":1,"supportsLatest":true}]}
 *   GET {link}/source/{id}/popular?page=1
 *   GET {link}/source/{id}/latest?page=1
 *   GET {link}/source/{id}/search?page=1&q=judul
 *     -> {"mangas":[{"url":"...","title":"...","thumbnail":"..."}],"hasNext":true}
 *   GET {link}/source/{id}/details?url=...
 *     -> {"title":"...","author":"...","artist":"...","description":"...",
 *         "genre":"...","status":1,"thumbnail":"..."}
 *   GET {link}/source/{id}/chapters?url=...
 *     -> {"chapters":[{"url":"...","name":"...","number":1.0}]}
 *   GET {link}/source/{id}/pages?url=...
 *     -> {"pages":[{"url":"https://.../001.jpg"}]}
 *
 * Bentuk JSON sama persis hasil parse modul WASM (WasmSource), jadi source
 * yang sama bisa jalan di HP (WASM) atau di Worker (gateway) tanpa ubah app.
 * Link tersimpan di filesDir/worker-sources.json; katalog di-cache di file
 * yang sama supaya source tetap muncul saat offline, di-refresh saat online.
 */
object WorkerCatalogStore {

    const val FORMAT = "komikku-worker/1"

    data class WorkerEntry(
        val link: String,
        val sources: List<JSONObject>,
    )

    private fun file(context: Context) = File(context.filesDir, "worker-sources.json")

    fun normalizeLink(raw: String): String {
        var link = raw.trim().trimEnd('/')
        if (link.isEmpty()) throw IOException("Link kosong")
        if (!link.startsWith("http://") && !link.startsWith("https://")) link = "https://$link"
        // User boleh menempel link katalog penuh; potong ke basisnya.
        link = link.removeSuffix("/catalog.json").trimEnd('/')
        link.toHttpUrlOrNull() ?: throw IOException("Link tidak valid: $raw")
        return link
    }

    fun list(context: Context): List<WorkerEntry> {
        val text = runCatching { file(context).readText() }.getOrNull() ?: return emptyList()
        val root = runCatching { JSONObject(text) }.getOrNull() ?: return emptyList()
        val workers = root.optJSONArray("workers") ?: return emptyList()
        return List(workers.length()) { workers.optJSONObject(it) ?: JSONObject() }
            .mapNotNull { entry ->
                val link = entry.optString("link").takeIf { it.isNotEmpty() } ?: return@mapNotNull null
                val sources = entry.optJSONArray("sources") ?: JSONArray()
                WorkerEntry(
                    link,
                    List(sources.length()) { sources.optJSONObject(it) ?: JSONObject() },
                )
            }
    }

    private fun save(context: Context, entries: List<WorkerEntry>) {
        val workers = JSONArray()
        entries.forEach { entry ->
            workers.put(
                JSONObject()
                    .put("link", entry.link)
                    .put("sources", JSONArray(entry.sources)),
            )
        }
        val tmp = File(context.filesDir, "worker-sources.json.tmp")
        tmp.writeText(JSONObject().put("workers", workers).toString())
        if (!tmp.renameTo(file(context))) {
            tmp.delete()
            throw IOException("Gagal menyimpan katalog Worker")
        }
    }

    /** Ambil + validasi katalog dari link; lempar [IOException] bila tidak sah. */
    fun fetchCatalog(link: String, client: OkHttpClient = defaultClient()): List<JSONObject> {
        val request = Request.Builder().url("$link/catalog.json").build()
        val body = client.newCall(request).execute().use { response ->
            if (!response.isSuccessful) throw IOException("Worker balas HTTP ${response.code}")
            response.body.string()
        }
        val root = runCatching { JSONObject(body) }.getOrNull()
            ?: throw IOException("Katalog bukan JSON")
        val format = root.optString("format")
        if (format.isNotEmpty() && format != FORMAT) {
            throw IOException("Format $format tidak didukung, wajib $FORMAT")
        }
        val sources = root.optJSONArray("sources")
            ?: throw IOException("Katalog tanpa daftar sources")
        val parsed = List(sources.length()) { sources.optJSONObject(it) ?: JSONObject() }
            .filter { it.optString("id").isNotEmpty() && it.optString("name").isNotEmpty() }
        if (parsed.isEmpty()) throw IOException("Katalog Worker kosong")
        return parsed
    }

    /** Tambah/refresh link Worker; kembalikan entri tersimpan. */
    fun add(context: Context, rawLink: String): WorkerEntry {
        val link = normalizeLink(rawLink)
        val entry = WorkerEntry(link, fetchCatalog(link))
        save(context, list(context).filter { it.link != link } + entry)
        return entry
    }

    fun remove(context: Context, link: String) {
        save(context, list(context).filter { it.link != link })
    }

    /** Semua source Worker tersimpan, siap didaftarkan ke source manager. */
    fun loadSources(context: Context): List<WorkerSource> =
        list(context).flatMap { entry ->
            entry.sources.map { WorkerSource(entry.link, it) }
        }

    private fun defaultClient(): OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
        .build()
}

/** Satu source dari katalog Worker; semua panggilan lewat endpoint JSON Worker. */
class WorkerSource(
    private val workerLink: String,
    private val meta: JSONObject,
) : HttpSource() {

    private val sourceKey: String = meta.optString("id")
    override val name: String = meta.optString("name", "Worker source")
    override val lang: String = meta.optString("lang", "en")
    override val baseUrl: String = meta.optString("baseUrl")
    override val versionId: Int = meta.optInt("versionId", 1)
    override val supportsLatest: Boolean = meta.optBoolean("supportsLatest", false)

    private fun endpoint(kind: String, page: Int = 1, query: String = "", url: String = ""): Request {
        val params = mutableListOf("page=$page")
        if (query.isNotEmpty()) params += "q=${URLEncoder.encode(query, "UTF-8")}"
        if (url.isNotEmpty()) params += "url=${URLEncoder.encode(url, "UTF-8")}"
        return GET("$workerLink/source/$sourceKey/$kind?${params.joinToString("&")}", headers)
    }

    private fun json(response: Response): JSONObject {
        val root = JSONObject(response.body.string())
        root.optString("error").takeIf { it.isNotEmpty() }
            ?.let { throw IOException("$name Worker: $it") }
        return root
    }

    private fun mangasPage(response: Response): MangasPage {
        val root = json(response)
        val mangas = root.optJSONArray("mangas").toObjectList().map { item ->
            SMangaImpl().apply {
                url = item.optString("url")
                title = item.optString("title")
                thumbnail_url = item.optString("thumbnail").takeIf { it.isNotEmpty() }
            }
        }
        return MangasPage(mangas, root.optBoolean("hasNext", false))
    }

    override fun popularMangaRequest(page: Int): Request = endpoint("popular", page)
    override fun popularMangaParse(response: Response): MangasPage = mangasPage(response)

    override fun latestUpdatesRequest(page: Int): Request = endpoint("latest", page)
    override fun latestUpdatesParse(response: Response): MangasPage = mangasPage(response)

    override fun searchMangaRequest(page: Int, query: String, filters: FilterList): Request =
        endpoint("search", page, query)

    override fun searchMangaParse(response: Response): MangasPage = mangasPage(response)

    override fun mangaDetailsRequest(manga: SManga): Request = endpoint("details", url = manga.url)

    override fun mangaDetailsParse(response: Response): SManga {
        val root = json(response)
        return SMangaImpl().apply {
            title = root.optString("title")
            author = root.optString("author").takeIf { it.isNotEmpty() }
            artist = root.optString("artist").takeIf { it.isNotEmpty() }
            description = root.optString("description").takeIf { it.isNotEmpty() }
            genre = root.optString("genre").takeIf { it.isNotEmpty() }
            status = root.optInt("status", SManga.UNKNOWN)
            thumbnail_url = root.optString("thumbnail").takeIf { it.isNotEmpty() }
            initialized = true
        }
    }

    override fun chapterListRequest(manga: SManga): Request = endpoint("chapters", url = manga.url)

    override fun chapterListParse(response: Response): List<SChapter> =
        json(response).optJSONArray("chapters").toObjectList().map { item ->
            SChapterImpl().apply {
                url = item.optString("url")
                name = item.optString("name")
                chapter_number = item.optDouble("number", -1.0).toFloat()
            }
        }

    override fun pageListRequest(chapter: SChapter): Request = endpoint("pages", url = chapter.url)

    override fun pageListParse(response: Response): List<Page> =
        json(response).optJSONArray("pages").toObjectList().mapIndexed { index, item ->
            Page(index, imageUrl = item.optString("url"))
        }
}

private fun JSONArray?.toObjectList(): List<JSONObject> =
    if (this == null) emptyList() else List(length()) { optJSONObject(it) ?: JSONObject() }
