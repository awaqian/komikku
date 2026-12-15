// KMK -->
// Bench: batch Rust (UniFFI+JNA) vs jalur Kotlin lama
// (kotlinx.serialization decodeFromString<MangaDetails> per dokumen,
// persis LocalSource legacy details.json). Jalankan di host JVM:
//   kotlinc -Xplugin=kotlin-serialization-compiler-plugin.jar \
//     -cp jna.jar:kotlinx-serialization-json.jar:kotlinx-serialization-core.jar \
//     -d bench.jar rust-core/benches/ParsingBatchBench.kt \
//     app/src/main/java/eu/kanade/tachiyomi/core/rust/uniffi/komikku_rust_core.kt
//   java -Djna.library.path=rust-core/target/release \
//     -cp bench.jar:kotlin-stdlib.jar:jna.jar:kotlinx-serialization-json.jar:kotlinx-serialization-core.jar \
//     ParsingBatchBenchKt
import eu.kanade.tachiyomi.core.rust.uniffi.batchParseMangaDetails
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlin.system.measureNanoTime

@Serializable
class MangaDetailsBench(
    val title: String? = null,
    val author: String? = null,
    val artist: String? = null,
    val description: String? = null,
    val genre: List<String>? = null,
    val status: Int? = null,
)

private fun medianNs(block: () -> Long): Long {
    repeat(3) { block() }
    val samples = LongArray(9) { measureNanoTime { block() } }
    samples.sort()
    return samples[4]
}

fun main() {
    val json = Json { ignoreUnknownKeys = true }
    for (n in listOf(1, 10, 100, 1000)) {
        val docs = (0 until n).map { i ->
            """{"title":"Manga $i","author":"Author $i","artist":"Artist $i",""" +
                """"description":"Deskripsi chapter $i yang cukup panjang untuk realistis",""" +
                """"genre":["Action","Drama","Fantasy"],"status":1}"""
        }
        val bytes = docs.map { it.toByteArray() }
        // Parity: hasil batch == hasil Kotlin per dokumen.
        val batch = batchParseMangaDetails(bytes)
        check(batch.size == n)
        docs.forEachIndexed { i, doc ->
            val kt = json.decodeFromString<MangaDetailsBench>(doc)
            val rs = batch[i].details ?: error("rust error: ${batch[i].error}")
            check(rs.title == kt.title && rs.author == kt.author && rs.genre == kt.genre && rs.status == kt.status)
            check(batch[i].index == i.toUInt())
        }
        val reps = maxOf(1, 20000 / n)
        val kotlinNs = medianNs {
            var acc = 0L
            repeat(reps) { for (doc in docs) acc += json.decodeFromString<MangaDetailsBench>(doc).title!!.length }
            acc
        } / reps
        val rustNs = medianNs {
            var acc = 0L
            repeat(reps) { acc += batchParseMangaDetails(bytes).size }
            acc
        } / reps
        val ratio = kotlinNs.toDouble() / rustNs
        println(
            "batch_parse_manga_details N=$n | Kotlin: $kotlinNs ns | Rust(UniFFI): $rustNs ns | " +
                if (ratio >= 1) "%.2fx FASTER".format(ratio) else "%.2fx SLOWER".format(1 / ratio),
        )
    }
    println("ALL PARITY ASSERTIONS PASSED.")
}
// KMK <--
