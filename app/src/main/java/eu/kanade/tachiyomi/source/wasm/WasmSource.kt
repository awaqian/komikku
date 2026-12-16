package eu.kanade.tachiyomi.source.wasm

import android.content.Context
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import eu.kanade.tachiyomi.network.GET
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SChapterImpl
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaImpl
import eu.kanade.tachiyomi.source.online.HttpSource
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException

/**
 * A catalogue source whose logic is a Rust WASM module
 * (`komikku-wasm-source/1`, see rust-core/src/wasm_source.rs) instead of an
 * extension APK. The guest plans requests and parses responses as JSON; this
 * thin shell performs HTTP with the app client (Cloudflare handling, cookies)
 * plus the manifest's mirror failover. DoH is the app client's global
 * resolver; the manifest's dohHosts/dohEndpoints document the module's
 * expectation (Mangabat-plus parity) for hosts that pin resolvers per source.
 */
class WasmSource(
    private val moduleBytes: ByteArray,
    private val manifest: JSONObject,
) : HttpSource() {

    override val name: String = manifest.optString("name", "WASM source")
    override val lang: String = manifest.optString("lang", "en")
    override val baseUrl: String = manifest.optString("baseUrl")
    override val versionId: Int = manifest.optInt("versionId", 1)
    override val supportsLatest: Boolean = manifest.optBoolean("supportsLatest", false)

    // KMK full100-wasm2 -->
    /**
     * Manifest opt-in (`"preferWasm": true`): this module replaces the APK
     * extension with the same source id instead of falling back behind it.
     * This is the staged path to removing the APK extension loader: a source
     * flips to WASM-first once its module passes live tests, and the loader
     * can be deleted when every installed source has a WASM module.
     */
    val preferWasm: Boolean = manifest.optBoolean("preferWasm", false)
    // KMK full100-wasm2 <--

    private val mirrors: List<String> = manifest.optJSONArray("mirrors").toStringList()
        .ifEmpty { listOf(baseUrl) }
    private val retryCodes: Set<Int> = manifest.optJSONArray("retryCodes").toIntSet()
        .ifEmpty { setOf(403, 429, 500, 502, 503, 504) }

    override val client: OkHttpClient
        get() = super.client.newBuilder()
            .addInterceptor(::mirrorFailoverInterceptor)
            .build()

    /** Mangabat-plus parity: retry a failed GET once per other mirror host. */
    private fun mirrorFailoverInterceptor(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val hosts = mirrors.mapNotNull { runCatching { java.net.URI(it).host }.getOrNull() }
        if (request.method != "GET" || request.url.host !in hosts || hosts.size < 2) {
            return chain.proceed(request)
        }
        val first = runCatching { chain.proceed(request) }.getOrNull()
        if (first != null && (first.isSuccessful || first.code !in retryCodes)) return first
        first?.close()
        for (host in hosts) {
            if (host == request.url.host) continue
            val retry = request.newBuilder()
                .url(request.url.newBuilder().host(host).build())
                .header("Referer", "https://$host/")
                .build()
            val response = runCatching { chain.proceed(retry) }.getOrNull() ?: continue
            if (response.isSuccessful || response.code !in retryCodes) return response
            response.close()
        }
        throw IOException("$name WASM: semua mirror gagal (${request.url.host})")
    }

    private fun call(request: JSONObject): JSONObject {
        val out = RustCoreBridge.wasmSourceCall(moduleBytes, request.toString())
            ?: throw IOException("$name WASM: native host tidak tersedia")
        val json = JSONObject(out)
        json.optString("error").takeIf { it.isNotEmpty() }?.let { throw IOException("$name WASM: $it") }
        return json
    }

    private fun plannedRequest(kind: String, page: Int = 1, query: String = "", url: String = ""): Request {
        val plan = call(
            JSONObject()
                .put("action", "request")
                .put("kind", kind)
                .put("page", page)
                .put("query", query)
                .put("url", url),
        )
        return GET(plan.getString("url"), headers)
    }

    private fun parse(kind: String, response: Response): JSONObject {
        val body = response.body.string()
        return call(JSONObject().put("action", "parse").put("kind", kind).put("body", body))
    }

    private fun mangasPage(kind: String, response: Response): MangasPage {
        val json = parse(kind, response)
        val mangas = json.optJSONArray("mangas").toObjectList().map { item ->
            SMangaImpl().apply {
                url = item.optString("url")
                title = item.optString("title")
                thumbnail_url = item.optString("thumbnail").takeIf { it.isNotEmpty() }
            }
        }
        return MangasPage(mangas, json.optBoolean("hasNext", false))
    }

    override fun popularMangaRequest(page: Int): Request = plannedRequest("popular", page)
    override fun popularMangaParse(response: Response): MangasPage = mangasPage("popular", response)

    override fun latestUpdatesRequest(page: Int): Request = plannedRequest("latest", page)
    override fun latestUpdatesParse(response: Response): MangasPage = mangasPage("latest", response)

    override fun searchMangaRequest(page: Int, query: String, filters: FilterList): Request =
        plannedRequest("search", page, query)

    override fun searchMangaParse(response: Response): MangasPage = mangasPage("search", response)

    override fun mangaDetailsRequest(manga: SManga): Request =
        plannedRequest("details", url = manga.url)

    override fun mangaDetailsParse(response: Response): SManga {
        val json = parse("details", response)
        return SMangaImpl().apply {
            title = json.optString("title")
            author = json.optString("author").takeIf { it.isNotEmpty() }
            artist = json.optString("artist").takeIf { it.isNotEmpty() }
            description = json.optString("description").takeIf { it.isNotEmpty() }
            genre = json.optString("genre").takeIf { it.isNotEmpty() }
            status = json.optInt("status", SManga.UNKNOWN)
            thumbnail_url = json.optString("thumbnail").takeIf { it.isNotEmpty() }
            initialized = true
        }
    }

    override fun chapterListRequest(manga: SManga): Request =
        plannedRequest("chapters", url = manga.url)

    override fun chapterListParse(response: Response): List<SChapter> {
        val json = parse("chapters", response)
        return json.optJSONArray("chapters").toObjectList().map { item ->
            SChapterImpl().apply {
                url = item.optString("url")
                name = item.optString("name")
                chapter_number = item.optDouble("number", -1.0).toFloat()
            }
        }
    }

    override fun pageListRequest(chapter: SChapter): Request =
        plannedRequest("pages", url = chapter.url)

    override fun pageListParse(response: Response): List<Page> {
        val json = parse("pages", response)
        return json.optJSONArray("pages").toObjectList().mapIndexed { index, item ->
            Page(index, imageUrl = item.optString("url"))
        }
    }
}

private fun JSONArray?.toObjectList(): List<JSONObject> =
    if (this == null) emptyList() else List(length()) { optJSONObject(it) ?: JSONObject() }

private fun JSONArray?.toStringList(): List<String> =
    if (this == null) emptyList() else List(length()) { optString(it) }.filter { it.isNotEmpty() }

private fun JSONArray?.toIntSet(): Set<Int> =
    if (this == null) emptySet() else List(length()) { optInt(it) }.toSet()

/**
 * Catalogue of WASM source modules: bundled assets (`assets/wasm-sources/`)
 * plus user-installed modules (`filesDir/wasm-sources (file .wasm)`). Modules that
 * fail manifest validation are skipped; an APK extension with the same
 * source id wins over the WASM module (registration site enforces that), so
 * WASM sources live berdampingan with extensions as the fallback path.
 */
object WasmSourceCatalog {

    fun load(context: Context): List<WasmSource> {
        val modules = mutableListOf<ByteArray>()
        runCatching {
            context.assets.list("wasm-sources").orEmpty()
                .filter { it.endsWith(".wasm") }
                .forEach { name ->
                    runCatching {
                        modules += context.assets.open("wasm-sources/$name").use { it.readBytes() }
                    }
                }
        }
        runCatching {
            File(context.filesDir, "wasm-sources").listFiles()
                .orEmpty()
                .filter { it.isFile && it.name.endsWith(".wasm") }
                .forEach { file -> runCatching { modules += file.readBytes() } }
        }
        return modules.mapNotNull { bytes ->
            val manifestJson = RustCoreBridge.wasmSourceManifest(bytes) ?: return@mapNotNull null
            val manifest = runCatching { JSONObject(manifestJson) }.getOrNull()
                ?: return@mapNotNull null
            if (manifest.has("error") || manifest.optString("name").isEmpty()) {
                null
            } else {
                WasmSource(bytes, manifest)
            }
        }
    }
}
