// KMK -->
// JVM bench: UniFFI batch codec (JNA overhead included) vs the legacy
// Kotlin/JVM gzip path (java.util.zip, the same Deflater Okio wraps).
// Compile with the generated binding, run with -Djna.library.path=<release dir>.
import eu.kanade.tachiyomi.core.rust.uniffi.ffiBackupPackBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiBackupUnpackBatch
import eu.kanade.tachiyomi.core.rust.uniffi.ffiCompressBackup
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import java.util.zip.GZIPInputStream
import java.util.zip.GZIPOutputStream

fun payload(seed: Int, len: Int): ByteArray =
    ByteArray(len) { i -> ((i / 64 + seed) % 251).toByte() }

fun medianMs(run: () -> Unit): Double {
    run()
    val samples = DoubleArray(9)
    for (s in samples.indices) {
        val start = System.nanoTime()
        run()
        samples[s] = (System.nanoTime() - start) / 1e6
    }
    samples.sort()
    return samples[samples.size / 2]
}

fun kotlinPack(raw: ByteArray): ByteArray {
    val out = ByteArrayOutputStream()
    GZIPOutputStream(out).use { it.write(raw) }
    MessageDigest.getInstance("SHA-256").digest(raw)
    return out.toByteArray()
}

fun kotlinUnpack(blob: ByteArray): ByteArray {
    val raw = GZIPInputStream(ByteArrayInputStream(blob)).use { it.readBytes() }
    MessageDigest.getInstance("SHA-256").digest(raw)
    return raw
}

fun main() {
    for ((count, len) in listOf(100 to 10_240, 10 to 1_048_576, 1 to 1_048_576)) {
        val payloads = (0 until count).map { payload(it, len) }
        val blobs = ffiBackupPackBatch(payloads).map { it.gzip }
        val packBatch = medianMs { ffiBackupPackBatch(payloads) }
        val packItem = medianMs { payloads.forEach { ffiCompressBackup(it) } }
        val packKotlin = medianMs { payloads.forEach { kotlinPack(it) } }
        val unpackBatch = medianMs { ffiBackupUnpackBatch(blobs) }
        val unpackKotlin = medianMs { blobs.forEach { kotlinUnpack(it) } }
        println(
            "pack   n=$count len=$len: batch %.3f ms, uniffi-per-item %.3f ms, kotlin-gzip+sha256 %.3f ms"
                .format(packBatch, packItem, packKotlin),
        )
        println(
            "unpack n=$count len=$len: batch %.3f ms, kotlin-gunzip+sha256 %.3f ms"
                .format(unpackBatch, unpackKotlin),
        )
    }
}
// KMK <--
