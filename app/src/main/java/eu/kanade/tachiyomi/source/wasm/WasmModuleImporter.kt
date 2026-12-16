package eu.kanade.tachiyomi.source.wasm

import android.content.Context
import android.net.Uri
import eu.kanade.tachiyomi.core.rust.RustCoreBridge
import org.json.JSONObject
import java.io.File
import java.io.IOException

/**
 * Import pintu masuk modul WASM source dari file pilihan user.
 *
 * Alur: SAF picker (.wasm) -> baca bytes -> validasi manifest lewat host
 * Rust (format `komikku-wasm-source/1`, nama wajib, tanpa error) ->
 * simpan ke `filesDir/wasm-sources/<nama-aman>.wasm` -> katalog dinamis
 * [WasmSourceCatalog] membacanya saat source manager dimuat ulang.
 * Modul bawaan assets tidak bisa dihapus dari sini; hanya modul import.
 */
object WasmModuleImporter {

    const val FORMAT = "komikku-wasm-source/1"
    private const val MAX_BYTES = 8 * 1024 * 1024

    data class InstalledModule(
        val file: File,
        val name: String,
        val lang: String,
        val baseUrl: String,
        val sizeBytes: Long,
    )

    fun dir(context: Context): File = File(context.filesDir, "wasm-sources").apply { mkdirs() }

    /** Validasi bytes modul; lempar [IOException] dengan alasan bila tidak sah. */
    fun validate(bytes: ByteArray): JSONObject {
        if (bytes.isEmpty()) throw IOException("File kosong")
        if (bytes.size > MAX_BYTES) throw IOException("Modul terlalu besar: ${bytes.size} byte")
        if (!bytes.startsWithWasmMagic()) throw IOException("Bukan file .wasm")
        val manifestJson = RustCoreBridge.wasmSourceManifest(bytes)
            ?: throw IOException("Host Rust tidak tersedia")
        val manifest = runCatching { JSONObject(manifestJson) }.getOrNull()
            ?: throw IOException("Manifest tidak terbaca")
        manifest.optString("error").takeIf { it.isNotEmpty() }
            ?.let { throw IOException("Manifest ditolak: $it") }
        val format = manifest.optString("format")
        if (format.isNotEmpty() && format != FORMAT) {
            throw IOException("Format $format tidak didukung, wajib $FORMAT")
        }
        if (manifest.optString("name").isEmpty()) throw IOException("Manifest tanpa nama source")
        return manifest
    }

    /** Import dari Uri SAF; kembalikan modul terpasang. */
    fun importFromUri(context: Context, uri: Uri): InstalledModule {
        val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            ?: throw IOException("File tidak bisa dibuka")
        val manifest = validate(bytes)
        val safeName = manifest.optString("name")
            .lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-')
            .ifEmpty { "wasm-source" }
        val target = File(dir(context), "$safeName.wasm")
        val tmp = File(dir(context), "$safeName.wasm.tmp")
        tmp.writeBytes(bytes)
        if (!tmp.renameTo(target)) {
            tmp.delete()
            throw IOException("Gagal menyimpan modul")
        }
        return InstalledModule(
            file = target,
            name = manifest.optString("name"),
            lang = manifest.optString("lang", "en"),
            baseUrl = manifest.optString("baseUrl"),
            sizeBytes = target.length(),
        )
    }

    /** Daftar modul import yang sah di filesDir. */
    fun listInstalled(context: Context): List<InstalledModule> =
        dir(context).listFiles().orEmpty()
            .filter { it.isFile && it.name.endsWith(".wasm") }
            .mapNotNull { file ->
                runCatching {
                    val manifest = validate(file.readBytes())
                    InstalledModule(
                        file = file,
                        name = manifest.optString("name"),
                        lang = manifest.optString("lang", "en"),
                        baseUrl = manifest.optString("baseUrl"),
                        sizeBytes = file.length(),
                    )
                }.getOrNull()
            }
            .sortedBy { it.name.lowercase() }

    /** Hapus modul import; modul bawaan assets tidak tersentuh. */
    fun delete(module: InstalledModule): Boolean =
        module.file.parentFile?.name == "wasm-sources" && module.file.delete()

    private fun ByteArray.startsWithWasmMagic(): Boolean =
        size >= 4 && this[0] == 0x00.toByte() && this[1] == 0x61.toByte() &&
            this[2] == 0x73.toByte() && this[3] == 0x6D.toByte()
}
