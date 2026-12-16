package eu.kanade.tachiyomi.core.rust

// KMK -->
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RustBridgeSmokeTest {
    @Test
    fun loadsNativeCoreAndHashesEmptyPage() {
        assertTrue(RustCoreBridge.isNativeLoaded)
        assertEquals(
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
            RustCoreBridge.hashPageBytes(byteArrayOf()),
        )
    }
}
// KMK <--
