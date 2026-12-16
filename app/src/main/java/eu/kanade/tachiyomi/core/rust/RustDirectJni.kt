package eu.kanade.tachiyomi.core.rust

/**
 * Direct Static JNI fast-path (`extern "system"`) bypassing JNA & UniFFI reflection
 * for ultra-hot startup and per-request calls (~0.3 us overhead vs ~110 us JNA).
 */
object RustDirectJni {

    val isAvailable: Boolean = runCatching {
        System.loadLibrary("komikku_rust_core")
        true
    }.getOrDefault(false)

    @JvmStatic
    private external fun nativePrefetchFile(path: String, maxBytes: Long): Int

    @JvmStatic
    private external fun nativeAimdAcquireMs(host: String, nowMs: Long): Long

    fun prefetchFile(path: String, maxBytes: Long = 16L * 1024 * 1024): Int {
        if (!isAvailable || path.isEmpty()) return 0
        return runCatching { nativePrefetchFile(path, maxBytes) }.getOrDefault(0)
    }

    fun aimdAcquireWaitMs(host: String, nowMs: Long = System.currentTimeMillis()): Long {
        if (!isAvailable || host.isBlank()) return 0L
        return runCatching { nativeAimdAcquireMs(host, nowMs) }.getOrDefault(0L)
    }
}
