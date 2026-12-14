import eu.kanade.tachiyomi.core.rust.RustCoreBridge as Core
import eu.kanade.tachiyomi.core.rust.RustLayoutInputBubble
import eu.kanade.tachiyomi.core.rust.RustNormalizedRect
import eu.kanade.tachiyomi.core.rust.RustTranslationJob
import java.awt.image.BufferedImage
import java.io.ByteArrayOutputStream
import javax.imageio.ImageIO
import kotlin.system.measureNanoTime

// Host JVM only. Compile against each revision's real facade and use separate JVMs.
fun main(args: Array<String>) {
    if (args.firstOrNull() == "fallback") {
        check(!Core.isNativeLoaded && Core.hashPageBytes(byteArrayOf()).startsWith("e3b0c442"))
        return
    }
    check(Core.isNativeLoaded && !Core.engineSummary().endsWith("unknown"))
    val bytes = ByteArray(65536) { it.toByte() }
    val image = ByteArrayOutputStream().apply {
        ImageIO.write(BufferedImage(64, 64, BufferedImage.TYPE_INT_RGB), "png", this)
    }.toByteArray()
    val bubbles = List(8) { RustLayoutInputBubble("$it", RustNormalizedRect(.1f, .1f, .6f, .6f), "漫画 🎨") }
    val jobs = listOf(RustTranslationJob("job", 42, 0, "key"))
    fun queue(): Any {
        check(Core.enqueueChapter(42, jobs) == 1)
        Core.reprioritizeChapter(42, -1)
        val next = Core.nextJob()
        check(next?.job_id == "job" && next.priority == 10_000 && Core.nextJob() == null)
        Core.markDone(42, "job", true)
        return Core.progress(42).also { Core.cancelChapter(42) }
    }
    val tests = linkedMapOf<String, () -> Any>(
        "version" to { Core.engineSummary().substringAfterLast('v') },
        "hash" to { Core.hashPageBytes(bytes) },
        "key" to { Core.translationCacheKey("hash", "JA", "翻訳", -1) },
        "resize" to { Core.decodeAndResize(image, 32, 32).contentHashCode() },
        "detect" to { Core.detectBubbleCandidates(image) },
        "layout" to { Core.computeBubbleLayouts(bubbles, 360, 640) },
        "queue" to { queue() },
    )
    for ((name, call) in tests) {
        println("$name ${call()}")
        repeat(100) { call() }
        val samples = List(7) { measureNanoTime { repeat(200) { call() } } / 200 }
        System.err.println("$name ${samples.sorted()[3]} ns/op")
    }
}
