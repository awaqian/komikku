import com.sun.jna.Native
import com.sun.jna.Pointer
import eu.kanade.tachiyomi.core.rust.uniffi.ArchiveCacheEntryMeta
import eu.kanade.tachiyomi.core.rust.uniffi.ArchiveEvictionRequest
import eu.kanade.tachiyomi.core.rust.uniffi.cbzEntriesBatch
import eu.kanade.tachiyomi.core.rust.uniffi.cbzExtractAll
import eu.kanade.tachiyomi.core.rust.uniffi.cbzExtractMappedToFiles
import eu.kanade.tachiyomi.core.rust.uniffi.cbzExtractPages
import eu.kanade.tachiyomi.core.rust.uniffi.cbzInspectBatch
import eu.kanade.tachiyomi.core.rust.uniffi.cbzValidBatch
import eu.kanade.tachiyomi.core.rust.uniffi.evictionCountsBatch
import eu.kanade.tachiyomi.core.rust.uniffi.imageCacheKeysBatch
import eu.kanade.tachiyomi.core.rust.uniffi.planCacheEviction
import eu.kanade.tachiyomi.util.lang.Hash
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.RandomAccessFile
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.util.Random
import java.util.zip.CRC32
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream
import kotlin.system.measureNanoTime

private data class KotlinCacheEntry(
    val key: String,
    val sizeBytes: Long,
    val lastModifiedMs: Long,
)

private data class KotlinEvictionPlan(
    val evictKeys: List<String>,
    val evictedBytes: Long,
    val remainingBytes: Long,
)

@Volatile
private var blackhole: Any? = null

private fun measureMedianNs(
    warmup: Int,
    samples: Int,
    itersPerSample: Int,
    block: () -> Any?,
): Long {
    // Warm up for at least the given count and at least 300 ms so both paths run JIT-compiled.
    val warmupStart = System.nanoTime()
    var warmed = 0
    while (warmed < warmup || System.nanoTime() - warmupStart < 300_000_000L) {
        blackhole = block()
        warmed++
    }
    val results = LongArray(samples)
    for (s in 0 until samples) {
        val elapsed = measureNanoTime {
            repeat(itersPerSample) { blackhole = block() }
        }
        results[s] = elapsed / itersPerSample
    }
    results.sort()
    return results[samples / 2]
}

private fun makeCbz(
    pageCount: Int,
    pageSize: Int,
    deflated: Boolean,
    seed: Long,
): Pair<ByteArray, List<String>> {
    val rng = Random(seed)
    val baos = ByteArrayOutputStream(pageCount * pageSize + 4096)
    val names = ArrayList<String>(pageCount)
    ZipOutputStream(baos).use { zos ->
        val payload = ByteArray(pageSize)
        for (i in 0 until pageCount) {
            val name = "ch/${i.toString().padStart(4, '0')}.jpg"
            names.add(name)
            // Mix structured compressible runs + pseudo-random bytes so Deflate has realistic work
            for (b in 0 until pageSize) {
                payload[b] = if ((b and 3) == 0) rng.nextInt(256).toByte() else ((i + b) and 0xFF).toByte()
            }
            val entry = ZipEntry(name)
            if (deflated) {
                entry.method = ZipEntry.DEFLATED
            } else {
                entry.method = ZipEntry.STORED
                entry.size = payload.size.toLong()
                entry.compressedSize = payload.size.toLong()
                val crc = CRC32()
                crc.update(payload)
                entry.crc = crc.value
            }
            zos.putNextEntry(entry)
            zos.write(payload)
            zos.closeEntry()
        }
    }
    return baos.toByteArray() to names
}

private fun kotlinCbzEntries(bytes: ByteArray): List<String> {
    val out = ArrayList<String>()
    ZipInputStream(ByteArrayInputStream(bytes)).use { zis ->
        while (true) {
            val entry = zis.nextEntry ?: break
            if (!entry.isDirectory) {
                out.add(entry.name)
            }
        }
    }
    return out
}

private fun kotlinCbzValid(bytes: ByteArray): Boolean {
    return try {
        val buf = ByteArray(8192)
        ZipInputStream(ByteArrayInputStream(bytes)).use { zis ->
            while (true) {
                val entry = zis.nextEntry ?: break
                while (zis.read(buf) >= 0) {
                    // stream to EOF so ZipInputStream checks CRC32
                }
                if (entry.name.contains("..")) return false
            }
        }
        true
    } catch (_: Exception) {
        false
    }
}

private fun kotlinCbzExtractAllSinglePass(bytes: ByteArray): Map<String, ByteArray> {
    val out = LinkedHashMap<String, ByteArray>()
    ZipInputStream(ByteArrayInputStream(bytes)).use { zis ->
        while (true) {
            val entry = zis.nextEntry ?: break
            if (!entry.isDirectory) {
                out[entry.name] = zis.readBytes()
            }
        }
    }
    return out
}

private fun kotlinCbzExtractPagesRescan(bytes: ByteArray, names: List<String>): List<ByteArray?> {
    // Mirrors ArchivePageLoader's current O(N^2) pattern: reader.getInputStream(entry.name)
    // opens a fresh sequential stream per requested page and walks headers until name matches.
    val out = ArrayList<ByteArray?>(names.size)
    for (target in names) {
        var found: ByteArray? = null
        ZipInputStream(ByteArrayInputStream(bytes)).use { zis ->
            while (true) {
                val entry = zis.nextEntry ?: break
                if (entry.name == target) {
                    found = zis.readBytes()
                    break
                }
            }
        }
        out.add(found)
    }
    return out
}

private fun kotlinEvictionCount(sizes: List<Long>, budget: Long): Long {
    var rem = budget
    for (i in sizes.lastIndex downTo 0) {
        val s = sizes[i]
        if (s > rem) return (i + 1).toLong()
        rem -= s
    }
    return 0L
}

private fun kotlinPlanCacheEviction(entries: List<KotlinCacheEntry>, budget: Long): KotlinEvictionPlan {
    val sorted = entries.sortedWith(compareBy<KotlinCacheEntry> { it.lastModifiedMs }.thenBy { it.key })
    var remBudget = budget
    var evictN = 0
    var remainingBytes = 0L
    for (i in sorted.lastIndex downTo 0) {
        val s = sorted[i].sizeBytes
        if (s > remBudget) {
            evictN = i + 1
            break
        }
        remBudget -= s
        remainingBytes += s
    }
    val evictKeys = ArrayList<String>(evictN)
    var evictedBytes = 0L
    for (i in 0 until evictN) {
        evictKeys.add(sorted[i].key)
        evictedBytes += sorted[i].sizeBytes
    }
    return KotlinEvictionPlan(evictKeys, evictedBytes, remainingBytes)
}

private fun report(name: String, kotlinNs: Long, rustNs: Long, extra: String = "") {
    val ratio = kotlinNs.toDouble() / rustNs.toDouble()
    val verdict = if (ratio >= 1.0) String.format("%.2fx FASTER", ratio) else String.format("%.2fx SLOWER", 1.0 / ratio)
    println(String.format("%-44s | Kotlin: %11d ns | Rust(UniFFI): %11d ns | %s %s", name, kotlinNs, rustNs, verdict, extra))
}

fun main(args: Array<String>) {
    if (args.firstOrNull() == "extract") {
        benchExtractMappedToFiles()
        return
    }
    println("=== End-to-End Benchmark: Rust Batch (UniFFI + JNA) vs Kotlin/JVM ===")

    // 1. Image Cache Keys (MD5 hex)
    for (n in listOf(10, 100, 1000)) {
        val keys = List(n) { i ->
            "https://cdn.example.org/manga/章-$i/chapter-042/page_${i.toString().padStart(4, '0')}.jpg?token=abcdef0123456789"
        }
        val ktOut = keys.map { Hash.md5(it) }
        val rsOut = imageCacheKeysBatch(keys)
        check(ktOut == rsOut) { "MD5 parity mismatch for N=$n!" }

        val iters = if (n >= 1000) {
            20
        } else if (n >= 100) {
            100
        } else {
            500
        }
        val ktNs = measureMedianNs(20, 9, iters) { keys.map { Hash.md5(it) } }
        val rsBatchNs = measureMedianNs(20, 9, iters) { imageCacheKeysBatch(keys) }
        val perItemExtra = if (n == 100) {
            val rsSingleNs = measureMedianNs(10, 7, 10) { keys.map { imageCacheKeysBatch(listOf(it))[0] } }
            "(per-item UniFFI: $rsSingleNs ns)"
        } else {
            ""
        }
        report("image_cache_keys_batch (N=$n)", ktNs, rsBatchNs, perItemExtra)
    }

    // 2. Cache Eviction Counts Batch & Plan Cache Eviction
    run {
        val sizesKt = List(1000) { 65536L }
        val sizesU = List(1000) { 65536UL }
        val budget = 32L * 1024L * 1024L
        val reqsKt = List(100) { sizesKt to budget }
        val reqsRs = List(100) { ArchiveEvictionRequest(sizesU, budget.toULong()) }

        val ktOut = reqsKt.map { (s, b) -> kotlinEvictionCount(s, b) }
        val rsOut = evictionCountsBatch(reqsRs).map { it.toLong() }
        check(ktOut == rsOut) { "evictionCountsBatch parity mismatch!" }

        val ktNs = measureMedianNs(20, 9, 50) { reqsKt.map { (s, b) -> kotlinEvictionCount(s, b) } }
        val rsNs = measureMedianNs(20, 9, 50) { evictionCountsBatch(reqsRs) }
        report("eviction_counts_batch (100 x 1000)", ktNs, rsNs)
    }

    for (n in listOf(100, 1000)) {
        val rng = Random(42L + n)
        val ktEntries = List(n) { i ->
            KotlinCacheEntry(
                key = Hash.md5("img_$i"),
                sizeBytes = (16_384 + rng.nextInt(200_000)).toLong(),
                lastModifiedMs = 1_700_000_000_000L + rng.nextInt(100_000).toLong(),
            )
        }
        val rsEntries = ktEntries.map { ArchiveCacheEntryMeta(it.key, it.sizeBytes.toULong(), it.lastModifiedMs) }
        val budget = (n * 50_000L)

        val ktPlan = kotlinPlanCacheEviction(ktEntries, budget)
        val rsPlan = planCacheEviction(rsEntries, budget.toULong())
        check(ktPlan.evictKeys == rsPlan.evictKeys) { "planCacheEviction keys mismatch!" }
        check(ktPlan.evictedBytes == rsPlan.evictedBytes.toLong()) { "planCacheEviction evictedBytes mismatch!" }
        check(ktPlan.remainingBytes == rsPlan.remainingBytes.toLong()) { "planCacheEviction remainingBytes mismatch!" }

        val iters = if (n >= 1000) 20 else 100
        val ktNs = measureMedianNs(20, 9, iters) { kotlinPlanCacheEviction(ktEntries, budget) }
        val rsNs = measureMedianNs(20, 9, iters) { planCacheEviction(rsEntries, budget.toULong()) }
        report("plan_cache_eviction (N=$n)", ktNs, rsNs)
    }

    // 3. CBZ Multi-Archive Entries & Validation Batch (100 archives)
    for (deflated in listOf(false, true)) {
        val mode = if (deflated) "Deflate" else "Store"
        val archives = List(100) { i -> makeCbz(pageCount = 10, pageSize = 8192, deflated = deflated, seed = i.toLong()).first }

        val ktEntries = archives.map { kotlinCbzEntries(it) }
        val rsEntries = cbzEntriesBatch(archives)
        check(rsEntries.all { it.ok } && rsEntries.map { it.entries } == ktEntries) { "cbzEntriesBatch mismatch!" }

        val ktValid = archives.map { kotlinCbzValid(it) }
        val rsValid = cbzValidBatch(archives)
        check(ktValid == rsValid) { "cbzValidBatch mismatch!" }

        val rsInspect = cbzInspectBatch(archives, true)
        check(rsInspect.all { it.valid } && rsInspect.map { it.entries } == ktEntries) { "cbzInspectBatch mismatch!" }

        val ktEntNs = measureMedianNs(5, 7, 5) { archives.map { kotlinCbzEntries(it) } }
        val rsEntNs = measureMedianNs(5, 7, 5) { cbzEntriesBatch(archives) }
        report("cbz_entries_batch (100x10p, $mode)", ktEntNs, rsEntNs)

        val ktValNs = measureMedianNs(5, 7, 3) { archives.map { kotlinCbzValid(it) } }
        val rsValNs = measureMedianNs(5, 7, 3) { cbzValidBatch(archives) }
        report("cbz_valid_batch (100x10p, $mode)", ktValNs, rsValNs)

        val ktBothNs = measureMedianNs(5, 7, 3) { archives.map { kotlinCbzEntries(it) to kotlinCbzValid(it) } }
        val rsInspNs = measureMedianNs(5, 7, 3) { cbzInspectBatch(archives, true) }
        report("cbz_inspect_batch+crc (100x10p, $mode)", ktBothNs, rsInspNs)
    }

    // 4. CBZ 1000 small archives entries batch
    run {
        val archives = List(1000) { i -> makeCbz(pageCount = 4, pageSize = 1024, deflated = false, seed = 1000L + i).first }
        val ktEntries = archives.map { kotlinCbzEntries(it) }
        val rsEntries = cbzEntriesBatch(archives)
        check(rsEntries.all { it.ok } && rsEntries.map { it.entries } == ktEntries)
        val ktNs = measureMedianNs(3, 7, 2) { archives.map { kotlinCbzEntries(it) } }
        val rsNs = measureMedianNs(3, 7, 2) { cbzEntriesBatch(archives) }
        report("cbz_entries_batch (1000x4p, Store)", ktNs, rsNs)
    }

    // 5. CBZ Single-Archive Full Extraction (64 pages x 32 KiB, 100 pages x 64 KiB)
    for ((pages, size, deflated) in listOf(
        Triple(64, 32768, false),
        Triple(64, 32768, true),
        Triple(100, 65536, false),
        Triple(100, 65536, true),
    )) {
        val mode = if (deflated) "Deflate" else "Store"
        val (cbz, names) = makeCbz(pageCount = pages, pageSize = size, deflated = deflated, seed = 999L)
        val ktMap = kotlinCbzExtractAllSinglePass(cbz)
        val rsAll = cbzExtractAll(cbz)!!
        val rsPages = cbzExtractPages(cbz, names)!!
        check(rsAll.size == pages && rsPages.size == pages)
        for (i in 0 until pages) {
            val expected = ktMap[names[i]]!!
            check(rsAll[i].name == names[i] && rsAll[i].bytes.contentEquals(expected))
            check(rsPages[i]!!.contentEquals(expected))
        }

        val ktSinglePassNs = measureMedianNs(3, 7, 3) { kotlinCbzExtractAllSinglePass(cbz) }
        val ktRescanNs = measureMedianNs(1, 5, 1) { kotlinCbzExtractPagesRescan(cbz, names) }
        val rsAllNs = measureMedianNs(3, 7, 3) { cbzExtractAll(cbz) }
        val rsPagesNs = measureMedianNs(3, 7, 3) { cbzExtractPages(cbz, names) }

        report("cbz_extract_all vs 1-pass (${pages}p, $mode)", ktSinglePassNs, rsAllNs)
        report("cbz_extract_all vs rescan (${pages}p, $mode)", ktRescanNs, rsAllNs)
        report("cbz_extract_pages vs 1-pass (${pages}p, $mode)", ktSinglePassNs, rsPagesNs)
        report("cbz_extract_pages vs rescan (${pages}p, $mode)", ktRescanNs, rsPagesNs)
    }

    benchExtractMappedToFiles()
    println("ALL PARITY ASSERTIONS PASSED.")
}

// ArchivePageLoader CACHE_TO_DISK before this change: ArchiveReader.getInputStream(name) walks the headers from the
// start for every page, then the page is copied to its file.
private fun kotlinExtractToFilesRescan(bytes: ByteArray, names: List<String>, dests: List<File>) {
    for (i in names.indices) {
        ZipInputStream(ByteArrayInputStream(bytes)).use { zis ->
            while (true) {
                val entry = zis.nextEntry ?: break
                if (entry.name == names[i]) {
                    FileOutputStream(dests[i]).use { zis.copyTo(it) }
                    break
                }
            }
        }
    }
}

// Best case for the JVM, not what the app runs: one sequential pass writing every page.
private fun kotlinExtractToFilesOnePass(bytes: ByteArray, dests: Map<String, File>) {
    ZipInputStream(ByteArrayInputStream(bytes)).use { zis ->
        while (true) {
            val entry = zis.nextEntry ?: break
            dests[entry.name]?.let { dest -> FileOutputStream(dest).use { zis.copyTo(it) } }
        }
    }
}

private fun benchExtractMappedToFiles() {
    println("--- CACHE_TO_DISK: whole archive to files (archive mapped like ArchiveReader's Os.mmap) ---")
    for ((pages, size, deflated) in listOf(
        Triple(40, 262_144, false),
        Triple(40, 262_144, true),
        Triple(100, 65_536, false),
        Triple(100, 65_536, true),
        Triple(1000, 4_096, false),
    )) {
        val mode = if (deflated) "Deflate" else "Store"
        val (cbz, names) = makeCbz(pageCount = pages, pageSize = size, deflated = deflated, seed = 77L)
        val expected = kotlinCbzExtractAllSinglePass(cbz)
        val archive = File.createTempFile("archive-bench", ".cbz").apply { writeBytes(cbz) }
        val outDir = Files.createTempDirectory("archive-bench-out").toFile()
        val destFiles = names.map { File(outDir, it.substringAfterLast('/')) }
        val destPaths = destFiles.map { it.path }
        val destByName = names.zip(destFiles).toMap()
        RandomAccessFile(archive, "r").use { raf ->
            val mapped = raf.channel.map(FileChannel.MapMode.READ_ONLY, 0, raf.length())
            val address = Pointer.nativeValue(Native.getDirectBufferPointer(mapped)).toULong()
            val len = cbz.size.toULong()

            check(cbzExtractMappedToFiles(address, len, names, destPaths).toInt() == pages)
            names.forEachIndexed { i, name -> check(destFiles[i].readBytes().contentEquals(expected[name])) }
            kotlinExtractToFilesRescan(cbz, names, destFiles)
            names.forEachIndexed { i, name -> check(destFiles[i].readBytes().contentEquals(expected[name])) }

            val slow = deflated || pages >= 1000
            val rescanNs = measureMedianNs(1, if (slow) 3 else 5, 1) { kotlinExtractToFilesRescan(cbz, names, destFiles) }
            val onePassNs = measureMedianNs(3, 7, 2) { kotlinExtractToFilesOnePass(cbz, destByName) }
            val rustNs = measureMedianNs(3, 7, 2) { cbzExtractMappedToFiles(address, len, names, destPaths) }
            report("extract_mapped_to_files vs rescan (${pages}p, $mode)", rescanNs, rustNs)
            report("extract_mapped_to_files vs 1-pass (${pages}p, $mode)", onePassNs, rustNs)
            blackhole = mapped
        }
        outDir.deleteRecursively()
        archive.delete()
    }
}
